//! Clips sealed with the account's key (`contracts/recording.md` →
//! Encrypted with your key, ADR 0035).
//!
//! Without a hub the camera uploads plain video, and the cloud's FTPS
//! ingest seals each clip as it arrives with the account's current X25519
//! public key; only the owner's phones hold the private keys. The hub
//! inside the app opens them with the keys the phone gives it.
//!
//! `"CSA1" | chunkSize u32 BE | keyId (16) | ephemeral public key (32) |
//! salt (16) | chunks…`, with `fileKey = HKDF-SHA256(ikm = X25519(ephemeral,
//! recipient), salt, info = "camstead-clips-v1" || ephemeral public ||
//! recipient public)`. The chunks are as in the hub's `CSR1`:
//! ChaCha20-Poly1305 over up to `chunkSize` bytes, nonce = 7 zero bytes |
//! chunk index u32 BE | last-chunk flag, AAD = the object's key.

use aws_lc_rs::aead::{Aad, CHACHA20_POLY1305, LessSafeKey, Nonce, UnboundKey};
use aws_lc_rs::agreement::{self, PrivateKey, UnparsedPublicKey, X25519};
use aws_lc_rs::digest::{SHA256, digest};
use aws_lc_rs::hkdf::{HKDF_SHA256, KeyType, Salt};
use aws_lc_rs::rand::{SecureRandom, SystemRandom};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;

pub const MAGIC: &[u8; 4] = b"CSA1";
pub const CHUNK: usize = 1024 * 1024;
const KEY_ID_LEN: usize = 16;
const KEY_LEN: usize = 32;
const SALT_LEN: usize = 16;
const HEADER: usize = 4 + 4 + KEY_ID_LEN + KEY_LEN + SALT_LEN;
const TAG: usize = 16;
const INFO: &[u8] = b"camstead-clips-v1";

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SealError {
    #[error("not a clip sealed with a key")]
    NotSealed,
    #[error("this clip was sealed with another key")]
    OtherKey,
    #[error("the clip's seal doesn't check out")]
    Damaged,
    #[error("not an X25519 key")]
    BadKey,
    #[error("crypto: {0}")]
    Crypto(&'static str),
}

/// A key's id: the first 16 bytes of SHA-256(its raw public key).
pub fn key_id(public: &[u8; KEY_LEN]) -> [u8; KEY_ID_LEN] {
    let mut id = [0u8; KEY_ID_LEN];
    id.copy_from_slice(&digest(&SHA256, public).as_ref()[..KEY_ID_LEN]);
    id
}

/// [`key_id`] as the contract writes it (base64url, no padding).
pub fn key_id_text(public: &[u8; KEY_LEN]) -> String {
    B64.encode(key_id(public))
}

/// A raw 32-byte value from base64url (a public key or a seed).
pub fn decode_key(text: &str) -> Result<[u8; KEY_LEN], SealError> {
    let bytes = B64.decode(text.trim()).map_err(|_| SealError::BadKey)?;
    <[u8; KEY_LEN]>::try_from(bytes.as_slice()).map_err(|_| SealError::BadKey)
}

/// The public key of a private key's seed.
pub fn public_key(seed: &[u8; KEY_LEN]) -> Result<[u8; KEY_LEN], SealError> {
    let private = PrivateKey::from_private_key(&X25519, seed).map_err(|_| SealError::BadKey)?;
    let public = private.compute_public_key().map_err(|_| SealError::BadKey)?;
    <[u8; KEY_LEN]>::try_from(public.as_ref()).map_err(|_| SealError::BadKey)
}

struct Len32;
impl KeyType for Len32 {
    fn len(&self) -> usize {
        KEY_LEN
    }
}

fn file_key(shared: &[u8], salt: &[u8], ephemeral: &[u8], recipient: &[u8]) -> Result<LessSafeKey, SealError> {
    let mut key = [0u8; KEY_LEN];
    Salt::new(HKDF_SHA256, salt)
        .extract(shared)
        .expand(&[INFO, ephemeral, recipient], Len32)
        .and_then(|okm| okm.fill(&mut key))
        .map_err(|_| SealError::Crypto("hkdf"))?;
    Ok(LessSafeKey::new(
        UnboundKey::new(&CHACHA20_POLY1305, &key).map_err(|_| SealError::Crypto("key"))?,
    ))
}

/// X25519 of a seed and a public key, then the file key.
fn agree(seed: &[u8; KEY_LEN], peer: &[u8; KEY_LEN], salt: &[u8], ephemeral: &[u8], recipient: &[u8]) -> Result<LessSafeKey, SealError> {
    let private = PrivateKey::from_private_key(&X25519, seed).map_err(|_| SealError::BadKey)?;
    agreement::agree(&private, UnparsedPublicKey::new(&X25519, peer), SealError::BadKey, |shared| {
        file_key(shared, salt, ephemeral, recipient)
    })
}

fn nonce(index: u32, last: bool) -> Nonce {
    let mut n = [0u8; 12];
    n[7..11].copy_from_slice(&index.to_be_bytes());
    n[11] = u8::from(last);
    Nonce::assume_unique_for_key(n)
}

/// Seals `plain`, stored at `object_key`, for the holder of `recipient`'s
/// private key.
pub fn seal(recipient: &[u8; KEY_LEN], object_key: &str, plain: &[u8]) -> Result<Vec<u8>, SealError> {
    let rng = SystemRandom::new();
    let (mut ephemeral, mut salt) = ([0u8; KEY_LEN], [0u8; SALT_LEN]);
    rng.fill(&mut ephemeral).map_err(|_| SealError::Crypto("rng"))?;
    rng.fill(&mut salt).map_err(|_| SealError::Crypto("rng"))?;
    seal_with(recipient, object_key, plain, &ephemeral, &salt, CHUNK)
}

/// [`seal`] with a given ephemeral seed, salt and chunk size (the contract's
/// vector and tests).
pub fn seal_with(
    recipient: &[u8; KEY_LEN],
    object_key: &str,
    plain: &[u8],
    ephemeral_seed: &[u8; KEY_LEN],
    salt: &[u8; SALT_LEN],
    chunk: usize,
) -> Result<Vec<u8>, SealError> {
    let chunk = chunk.clamp(1, u32::MAX as usize);
    let ephemeral = public_key(ephemeral_seed)?;
    let key = agree(ephemeral_seed, recipient, salt, &ephemeral, recipient)?;
    let chunks = plain.len().div_ceil(chunk).max(1);
    let mut out = Vec::with_capacity(HEADER + plain.len() + chunks * TAG);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(chunk as u32).to_be_bytes());
    out.extend_from_slice(&key_id(recipient));
    out.extend_from_slice(&ephemeral);
    out.extend_from_slice(salt);
    for i in 0..chunks {
        let part = &plain[(i * chunk).min(plain.len())..((i + 1) * chunk).min(plain.len())];
        let mut buf = part.to_vec();
        let index = u32::try_from(i).map_err(|_| SealError::Crypto("too many chunks"))?;
        key.seal_in_place_append_tag(nonce(index, i + 1 == chunks), Aad::from(object_key.as_bytes()), &mut buf)
            .map_err(|_| SealError::Crypto("seal"))?;
        out.extend_from_slice(&buf);
    }
    Ok(out)
}

/// Whether bytes start like a clip sealed with a key.
pub fn is_sealed(bytes: &[u8]) -> bool {
    bytes.len() >= HEADER + TAG && &bytes[..4] == MAGIC
}

/// The id of the key a sealed clip needs.
pub fn sealed_key_id(bytes: &[u8]) -> Option<[u8; KEY_ID_LEN]> {
    is_sealed(bytes).then(|| {
        let mut id = [0u8; KEY_ID_LEN];
        id.copy_from_slice(&bytes[8..8 + KEY_ID_LEN]);
        id
    })
}

/// [`sealed_key_id`] as the contract writes it.
pub fn sealed_key_id_text(bytes: &[u8]) -> Option<String> {
    sealed_key_id(bytes).map(|id| B64.encode(id))
}

/// Opens a sealed clip read from `object_key` with a private key's seed. A
/// truncated, reordered, moved or altered clip fails as a whole.
pub fn open(seed: &[u8; KEY_LEN], object_key: &str, sealed: &[u8]) -> Result<Vec<u8>, SealError> {
    if !is_sealed(sealed) {
        return Err(SealError::NotSealed);
    }
    let recipient = public_key(seed)?;
    if sealed[8..8 + KEY_ID_LEN] != key_id(&recipient) {
        return Err(SealError::OtherKey);
    }
    let chunk = u32::from_be_bytes([sealed[4], sealed[5], sealed[6], sealed[7]]) as usize;
    if chunk == 0 {
        return Err(SealError::Damaged);
    }
    let at = 8 + KEY_ID_LEN;
    let ephemeral: [u8; KEY_LEN] = sealed[at..at + KEY_LEN].try_into().map_err(|_| SealError::Damaged)?;
    let salt = &sealed[at + KEY_LEN..HEADER];
    let key = agree(seed, &ephemeral, salt, &ephemeral, &recipient).map_err(|_| SealError::Damaged)?;
    let body = &sealed[HEADER..];
    let step = chunk + TAG;
    let chunks = body.len().div_ceil(step).max(1);
    let mut out = Vec::with_capacity(body.len());
    for i in 0..chunks {
        let part = &body[(i * step).min(body.len())..((i + 1) * step).min(body.len())];
        if part.len() < TAG {
            return Err(SealError::Damaged);
        }
        let mut buf = part.to_vec();
        let index = u32::try_from(i).map_err(|_| SealError::Damaged)?;
        let plain = key
            .open_in_place(nonce(index, i + 1 == chunks), Aad::from(object_key.as_bytes()), &mut buf)
            .map_err(|_| SealError::Damaged)?;
        out.extend_from_slice(plain);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEED: [u8; 32] = [7; 32];
    const OTHER: [u8; 32] = [9; 32];
    const OBJECT: &str = "r7/hub/cam/sub/2026-10-14/1791985707821_103925_c_01a13aad-8122-757d-91e0-7dddf7e12d7c.mp4.sealed";

    #[test]
    fn only_the_key_opens_it_and_only_where_it_was_stored() {
        let public = public_key(&SEED).unwrap();
        let plain: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
        let sealed = seal(&public, OBJECT, &plain).unwrap();
        assert!(is_sealed(&sealed));
        assert_eq!(sealed_key_id(&sealed), Some(key_id(&public)));
        assert!(!sealed[HEADER..].windows(32).any(|w| w == &plain[..32]), "no plaintext");
        assert_eq!(open(&SEED, OBJECT, &sealed).unwrap(), plain);
        assert_eq!(open(&OTHER, OBJECT, &sealed), Err(SealError::OtherKey));
        assert_eq!(open(&SEED, "r7/hub/cam/sub/elsewhere.mp4.sealed", &sealed), Err(SealError::Damaged));
        let mut cut = sealed.clone();
        cut.truncate(sealed.len() - 1_000_000);
        assert_eq!(open(&SEED, OBJECT, &cut), Err(SealError::Damaged), "a chunk short");
        let mut flipped = sealed.clone();
        flipped[HEADER + 10] ^= 1;
        assert_eq!(open(&SEED, OBJECT, &flipped), Err(SealError::Damaged));
        // An empty clip is one empty last chunk.
        let empty = seal(&public, OBJECT, b"").unwrap();
        assert_eq!(open(&SEED, OBJECT, &empty).unwrap(), b"");
        assert_eq!(open(&SEED, OBJECT, b"CSR1 the hub's own seal"), Err(SealError::NotSealed));
    }

    /// `contracts/fixtures/recording/sealed_to_key.json`: the same bytes from
    /// the same inputs, and they open.
    #[test]
    fn the_contracts_vector() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../contracts/fixtures/recording/sealed_to_key.json"
        );
        let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let s = |k: &str| v[k].as_str().unwrap().to_string();
        let seed = decode_key(&s("seed")).unwrap();
        let public = public_key(&seed).unwrap();
        assert_eq!(B64.encode(public), s("publicKey"));
        assert_eq!(key_id_text(&public), s("keyId"));
        let sealed = seal_with(
            &public,
            &s("objectKey"),
            s("plain").as_bytes(),
            &decode_key(&s("ephemeralSeed")).unwrap(),
            &<[u8; 16]>::try_from(B64.decode(s("salt")).unwrap().as_slice()).unwrap(),
            v["chunkSize"].as_u64().unwrap() as usize,
        )
        .unwrap();
        assert_eq!(B64.encode(&sealed), s("sealed"));
        assert_eq!(open(&seed, &s("objectKey"), &sealed).unwrap(), s("plain").as_bytes());
    }
}
