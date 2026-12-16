//! Sealed cloud clips (`contracts/recording.md` → Sealed clips, ADR 0029):
//! the hub encrypts every clip before it leaves the house, with a key only
//! the hub holds, so the bucket stores ciphertext and playback goes through
//! the hub.
//!
//! `"CSR1" | chunkSize u32 BE | salt (16) | chunks…`. Each chunk is
//! ChaCha20-Poly1305 over up to `chunkSize` bytes, keyed by HKDF-SHA256(the
//! hub's key, salt, `camstead-recording-v1`), nonce = 7 zero bytes | chunk
//! index u32 BE | last-chunk flag, AAD = the object's key.

use aws_lc_rs::aead::{Aad, CHACHA20_POLY1305, LessSafeKey, Nonce, UnboundKey};
use aws_lc_rs::hkdf::{HKDF_SHA256, KeyType, Salt};
use aws_lc_rs::rand::{SecureRandom, SystemRandom};

pub const MAGIC: &[u8; 4] = b"CSR1";
pub const CHUNK: usize = 1024 * 1024;
const SALT_LEN: usize = 16;
const HEADER: usize = 4 + 4 + SALT_LEN;
const TAG: usize = 16;
const INFO: &[u8] = b"camstead-recording-v1";
/// The hub's key in `hub.db` (meta, base64).
pub const META_KEY: &str = "recording_key";

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SealError {
    #[error("not a sealed clip")]
    NotSealed,
    #[error("the clip's seal doesn't check out")]
    Damaged,
    #[error("crypto: {0}")]
    Crypto(&'static str),
}

struct Len32;
impl KeyType for Len32 {
    fn len(&self) -> usize {
        32
    }
}

fn file_key(master: &[u8; 32], salt: &[u8]) -> Result<LessSafeKey, SealError> {
    let mut key = [0u8; 32];
    Salt::new(HKDF_SHA256, salt)
        .extract(master)
        .expand(&[INFO], Len32)
        .and_then(|okm| okm.fill(&mut key))
        .map_err(|_| SealError::Crypto("hkdf"))?;
    Ok(LessSafeKey::new(
        UnboundKey::new(&CHACHA20_POLY1305, &key).map_err(|_| SealError::Crypto("key"))?,
    ))
}

fn nonce(index: u32, last: bool) -> Nonce {
    let mut n = [0u8; 12];
    n[7..11].copy_from_slice(&index.to_be_bytes());
    n[11] = u8::from(last);
    Nonce::assume_unique_for_key(n)
}

/// A fresh random key (the hub's, once).
pub fn new_key() -> Result<[u8; 32], SealError> {
    let mut key = [0u8; 32];
    SystemRandom::new().fill(&mut key).map_err(|_| SealError::Crypto("rng"))?;
    Ok(key)
}

/// Encrypts `plain` for the object at `object_key`.
pub fn seal(master: &[u8; 32], object_key: &str, plain: &[u8]) -> Result<Vec<u8>, SealError> {
    let mut salt = [0u8; SALT_LEN];
    SystemRandom::new().fill(&mut salt).map_err(|_| SealError::Crypto("rng"))?;
    seal_with(master, object_key, plain, &salt, CHUNK)
}

/// [`seal`] with a given salt and chunk size (fixtures and tests).
pub fn seal_with(master: &[u8; 32], object_key: &str, plain: &[u8], salt: &[u8; SALT_LEN], chunk: usize) -> Result<Vec<u8>, SealError> {
    let chunk = chunk.clamp(1, u32::MAX as usize);
    let key = file_key(master, salt)?;
    let chunks = plain.len().div_ceil(chunk).max(1);
    let mut out = Vec::with_capacity(HEADER + plain.len() + chunks * TAG);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(chunk as u32).to_be_bytes());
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

/// Whether bytes start like a sealed clip.
pub fn is_sealed(bytes: &[u8]) -> bool {
    bytes.len() >= HEADER + TAG && &bytes[..4] == MAGIC
}

/// Decrypts a sealed clip read from `object_key`. A truncated, reordered,
/// moved or altered clip fails as a whole.
pub fn open(master: &[u8; 32], object_key: &str, sealed: &[u8]) -> Result<Vec<u8>, SealError> {
    if !is_sealed(sealed) {
        return Err(SealError::NotSealed);
    }
    let chunk = u32::from_be_bytes([sealed[4], sealed[5], sealed[6], sealed[7]]) as usize;
    if chunk == 0 {
        return Err(SealError::Damaged);
    }
    let key = file_key(master, &sealed[8..HEADER])?;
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

    const KEY: [u8; 32] = [7; 32];
    const OBJECT: &str = "r7/hub/cam/sub/2026-10-12/1791828000000_60000_c_0192a8f0-0000-7000-8000-00000000d101.mp4.sealed";

    #[test]
    fn round_trips_any_length() {
        for len in [0usize, 1, 15, 16, 17, 64, 1000] {
            let plain: Vec<u8> = (0..len).map(|i| i as u8).collect();
            let sealed = seal_with(&KEY, OBJECT, &plain, &[1; 16], 16).unwrap();
            assert!(is_sealed(&sealed));
            assert_eq!(open(&KEY, OBJECT, &sealed).unwrap(), plain, "{len}");
        }
        let plain = vec![9u8; CHUNK * 2 + 5];
        let sealed = seal(&KEY, OBJECT, &plain).unwrap();
        assert_eq!(sealed.len(), HEADER + plain.len() + 3 * TAG);
        assert_eq!(open(&KEY, OBJECT, &sealed).unwrap(), plain);
    }

    #[test]
    fn a_moved_cut_or_altered_clip_doesnt_open() {
        let plain = vec![3u8; 100];
        let sealed = seal_with(&KEY, OBJECT, &plain, &[2; 16], 32).unwrap();
        // Another key (another hub), another place (another camera or day).
        assert_eq!(open(&[8; 32], OBJECT, &sealed), Err(SealError::Damaged));
        assert_eq!(open(&KEY, "r7/hub/other/sub/x.mp4.sealed", &sealed), Err(SealError::Damaged));
        // The last chunk cut off: the one before isn't marked last.
        let cut = &sealed[..sealed.len() - (100 % 32 + TAG)];
        assert_eq!(open(&KEY, OBJECT, cut), Err(SealError::Damaged));
        // One byte flipped.
        let mut flipped = sealed.clone();
        flipped[HEADER + 3] ^= 1;
        assert_eq!(open(&KEY, OBJECT, &flipped), Err(SealError::Damaged));
        // Two chunks swapped.
        let mut swapped = sealed.clone();
        let (a, b) = (HEADER, HEADER + 32 + TAG);
        let first = sealed[a..b].to_vec();
        swapped[a..b].copy_from_slice(&sealed[b..b + 32 + TAG]);
        swapped[b..b + 32 + TAG].copy_from_slice(&first);
        assert_eq!(open(&KEY, OBJECT, &swapped), Err(SealError::Damaged));
        // A plain MP4 isn't sealed.
        assert_eq!(open(&KEY, OBJECT, b"\0\0\0\x18ftypisom"), Err(SealError::NotSealed));
    }

    #[test]
    fn salts_make_every_seal_different() {
        let a = seal(&KEY, OBJECT, b"same").unwrap();
        let b = seal(&KEY, OBJECT, b"same").unwrap();
        assert_ne!(a, b);
    }

    /// `contracts/fixtures/recording/sealed.json`: anyone can check their
    /// implementation against it.
    #[test]
    fn the_fixture_opens() {
        let path = format!("{}/../../../contracts/fixtures/recording/sealed.json", env!("CARGO_MANIFEST_DIR"));
        let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let hex = |k: &str| hex::decode(v[k].as_str().unwrap()).unwrap();
        let key: [u8; 32] = hex("key").try_into().unwrap();
        let object = v["objectKey"].as_str().unwrap();
        let salt: [u8; 16] = hex("salt").try_into().unwrap();
        let chunk = v["chunkSize"].as_u64().unwrap() as usize;
        let sealed = hex("sealed");
        assert_eq!(open(&key, object, &sealed).unwrap(), hex("plain"));
        assert_eq!(seal_with(&key, object, &hex("plain"), &salt, chunk).unwrap(), sealed);
    }

    #[test]
    #[ignore]
    fn write_fixture() {
        let key: [u8; 32] = core::array::from_fn(|i| i as u8);
        let salt: [u8; 16] = core::array::from_fn(|i| 0xa0 + i as u8);
        let object = "r7/0192a8f0-0000-7000-8000-00000000a001/0192a8f0-0000-7000-8000-00000000c001/sub/2026-10-12/1791828000000_60000_c_0192a8f0-0000-7000-8000-00000000d101.mp4.sealed";
        let plain = b"Not really an MP4: a short plaintext that spans three 32-byte chunks.";
        let sealed = seal_with(&key, object, plain, &salt, 32).unwrap();
        let v = serde_json::json!({
            "about": "contracts/recording.md: Sealed clips. chunkSize is 32 here to exercise several chunks; the hub uses 1 MiB.",
            "key": hex::encode(key), "salt": hex::encode(salt), "chunkSize": 32, "objectKey": object,
            "plain": hex::encode(plain), "sealed": hex::encode(sealed),
        });
        let path = format!("{}/../../../contracts/fixtures/recording/sealed.json", env!("CARGO_MANIFEST_DIR"));
        std::fs::write(path, serde_json::to_string_pretty(&v).unwrap() + "\n").unwrap();
    }
}
