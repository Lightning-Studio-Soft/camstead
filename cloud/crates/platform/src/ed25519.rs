//! Ed25519 signatures from hubs (rendezvous `hello`, push relay requests).
//! Keys and signatures travel as base64url; padded and unpadded forms are
//! both accepted, and keys are stored in the canonical unpadded form.

use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{ED25519, Ed25519KeyPair, KeyPair as _, UnparsedPublicKey};
use base64::Engine as _;

/// Decodes base64url with or without padding.
pub fn decode_b64url(s: &str) -> Option<Vec<u8>> {
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(s.trim().trim_end_matches('='))
        .ok()
}

/// base64url without padding.
pub fn encode_b64url(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// The canonical (unpadded base64url) form of a raw 32-byte public key,
/// or `None` if it isn't one.
pub fn canonical_public_key(b64: &str) -> Option<String> {
    let raw = decode_b64url(b64)?;
    (raw.len() == 32).then(|| encode_b64url(&raw))
}

/// True if `signature_b64` is a valid Ed25519 signature of `message` by the
/// raw public key `public_key_b64`.
pub fn verify(public_key_b64: &str, message: &[u8], signature_b64: &str) -> bool {
    let (Some(key), Some(sig)) = (decode_b64url(public_key_b64), decode_b64url(signature_b64))
    else {
        return false;
    };
    if key.len() != 32 || sig.len() != 64 {
        return false;
    }
    UnparsedPublicKey::new(&ED25519, key)
        .verify(message, &sig)
        .is_ok()
}

/// A signing key (tests, e2e and tools; hubs have their own).
pub struct Keypair(Ed25519KeyPair);

impl Keypair {
    pub fn generate() -> Self {
        let rng = SystemRandom::new();
        // Key generation only fails if the system RNG is broken.
        #[allow(clippy::expect_used)]
        let doc = Ed25519KeyPair::generate_pkcs8(&rng).expect("ed25519 keygen");
        #[allow(clippy::expect_used)]
        let pair = Ed25519KeyPair::from_pkcs8(doc.as_ref()).expect("ed25519 parse");
        Self(pair)
    }

    /// Raw public key, unpadded base64url.
    pub fn public_key_b64(&self) -> String {
        encode_b64url(self.0.public_key().as_ref())
    }

    /// Signature of `message`, unpadded base64url.
    pub fn sign_b64(&self, message: &[u8]) -> String {
        encode_b64url(self.0.sign(message).as_ref())
    }
}

impl std::fmt::Debug for Keypair {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Keypair({})", self.public_key_b64())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_verify_and_reject() {
        let k = Keypair::generate();
        let sig = k.sign_b64(b"camstead-rv-hub:abc");
        assert!(verify(&k.public_key_b64(), b"camstead-rv-hub:abc", &sig));
        assert!(!verify(&k.public_key_b64(), b"camstead-rv-hub:abd", &sig));
        let other = Keypair::generate();
        assert!(!verify(
            &other.public_key_b64(),
            b"camstead-rv-hub:abc",
            &sig
        ));
        assert!(!verify("not base64!", b"x", &sig));
        assert!(!verify(&k.public_key_b64(), b"x", "AAAA"));
    }

    #[test]
    fn padded_keys_are_canonicalized() {
        let k = Keypair::generate();
        let padded = format!("{}=", k.public_key_b64());
        assert_eq!(canonical_public_key(&padded), Some(k.public_key_b64()));
        assert_eq!(canonical_public_key("AAAA"), None);
        let sig = format!("{}==", k.sign_b64(b"m"));
        assert!(verify(&padded, b"m", &sig));
    }
}
