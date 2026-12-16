//! The ciphers eufy's cloud and P2P use (ported from eufy-sdk's
//! `core/crypto.ts` and `transport/p2p/codec.ts`, Apache-2.0; see `NOTICE`):
//!
//! - the cloud's `algo_ecdh`: a P-256 key exchange bootstrapped with the
//!   app's AES-128 "local key", bodies as `base64(IV ‖ AES-128-CBC-PKCS7)`
//!   under the shared key, `x-signature` an HMAC-SHA256;
//! - the login password, AES-256-CBC under a one-shot ECDH with eufy's
//!   static server key;
//! - P2P level 1 (AES-128-ECB, a key made of the station's serial and P2P
//!   id), level 2 (AES-256-GCM under a session key a station hands out
//!   ECIES-wrapped for its cloud cipher's key), and the per-stream media
//!   key the camera wraps with an RSA-1024 key of ours.

use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use aws_lc_rs::cipher::{
    AES_128, AES_256, DecryptingKey, DecryptionContext, EncryptingKey, EncryptionContext, PaddedBlockDecryptingKey,
    PaddedBlockEncryptingKey, UnboundCipherKey,
};
use aws_lc_rs::hmac;
use md5::{Digest, Md5};
use p256::elliptic_curve::sec1::ToSec1Point;
use p256::{PublicKey, SecretKey};
use rsa::traits::PublicKeyParts;
use rsa::{BigUint, Pkcs1v15Encrypt, RsaPrivateKey, RsaPublicKey};

/// The eufy_mega app's bootstrap key for `algo_ecdh` on `*.eufy.com`
/// (extracted from the app by eufy-sdk).
pub const MEGA_LOCAL_KEY_HEX: &str = "2500a7d5617812f9d52515b2c8f20a3d";
/// The bootstrap key of the `security-app*.eufylife.com` host (`get_ciphers`).
pub const LIFE_LOCAL_KEY_HEX: &str = "118c12c81e211149304bd70a0c071d01";
/// eufy's static server key the login password is encrypted for.
pub const SERVER_STATIC_PUBLIC_KEY_HEX: &str =
    "04c5c00c4f8d1197cc7c3167c52bf7acb054d722f0ef08dcd7e0883236e0d72a3868d9750cb47fa4619248f3d83f0f662671dadc6e2d31c2f41db0161651c7c076";
/// The additional data of every level-2 and media GCM frame.
pub const GCM_AAD: &[u8] = b"eufy security";

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("eufy crypto: {0}")]
pub struct CryptoError(pub &'static str);

fn aes_key(key: &[u8]) -> Result<UnboundCipherKey, CryptoError> {
    let alg = match key.len() {
        16 => &AES_128,
        32 => &AES_256,
        _ => return Err(CryptoError("an AES key is 16 or 32 bytes")),
    };
    UnboundCipherKey::new(alg, key).map_err(|_| CryptoError("AES key"))
}

/// AES-ECB, no padding: `data` is whole blocks.
pub fn ecb_encrypt(key: &[u8], data: &mut [u8]) -> Result<(), CryptoError> {
    if !data.len().is_multiple_of(16) {
        return Err(CryptoError("ECB takes whole blocks"));
    }
    let k = EncryptingKey::ecb(aes_key(key)?).map_err(|_| CryptoError("ECB key"))?;
    k.encrypt(data).map(|_| ()).map_err(|_| CryptoError("ECB"))
}

pub fn ecb_decrypt(key: &[u8], data: &mut [u8]) -> Result<(), CryptoError> {
    if !data.len().is_multiple_of(16) {
        return Err(CryptoError("ECB takes whole blocks"));
    }
    let k = DecryptingKey::ecb(aes_key(key)?).map_err(|_| CryptoError("ECB key"))?;
    k.decrypt(data, DecryptionContext::None).map(|_| ()).map_err(|_| CryptoError("ECB"))
}

/// AES-CBC with PKCS#7 padding.
pub fn cbc_encrypt(key: &[u8], iv: &[u8; 16], plain: &[u8]) -> Result<Vec<u8>, CryptoError> {
    let k = PaddedBlockEncryptingKey::cbc_pkcs7(aes_key(key)?).map_err(|_| CryptoError("CBC key"))?;
    let mut buf = plain.to_vec();
    k.less_safe_encrypt(&mut buf, EncryptionContext::Iv128((*iv).into()))
        .map_err(|_| CryptoError("CBC"))?;
    Ok(buf)
}

pub fn cbc_decrypt(key: &[u8], iv: &[u8; 16], cipher: &[u8]) -> Result<Vec<u8>, CryptoError> {
    let k = PaddedBlockDecryptingKey::cbc_pkcs7(aes_key(key)?).map_err(|_| CryptoError("CBC key"))?;
    let mut buf = cipher.to_vec();
    let plain = k
        .decrypt(&mut buf, DecryptionContext::Iv128((*iv).into()))
        .map_err(|_| CryptoError("CBC"))?;
    Ok(plain.to_vec())
}

/// AES-CBC without padding (the ECIES envelopes): whole blocks.
pub fn cbc_raw_decrypt(key: &[u8], iv: &[u8; 16], cipher: &[u8]) -> Result<Vec<u8>, CryptoError> {
    let mut out = cipher.to_vec();
    ecb_decrypt(key, &mut out)?;
    let mut prev = *iv;
    for (block, c) in out.chunks_mut(16).zip(cipher.chunks(16)) {
        for (b, p) in block.iter_mut().zip(prev) {
            *b ^= p;
        }
        prev.copy_from_slice(c);
    }
    Ok(out)
}

pub fn cbc_raw_encrypt(key: &[u8], iv: &[u8; 16], plain: &[u8]) -> Result<Vec<u8>, CryptoError> {
    if !plain.len().is_multiple_of(16) {
        return Err(CryptoError("CBC takes whole blocks here"));
    }
    let mut out = Vec::with_capacity(plain.len());
    let mut prev = *iv;
    for block in plain.chunks(16) {
        let mut x = [0u8; 16];
        for i in 0..16 {
            x[i] = block[i] ^ prev[i];
        }
        ecb_encrypt(key, &mut x)?;
        out.extend_from_slice(&x);
        prev = x;
    }
    Ok(out)
}

/// AES-256-GCM seal with [`GCM_AAD`]: the ciphertext and its tag.
pub fn gcm_seal(key: &[u8; 32], nonce: &[u8; 12], plain: &[u8]) -> Result<(Vec<u8>, [u8; 16]), CryptoError> {
    let k = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, key).map_err(|_| CryptoError("GCM key"))?);
    let mut buf = plain.to_vec();
    let tag = k
        .seal_in_place_separate_tag(Nonce::assume_unique_for_key(*nonce), Aad::from(GCM_AAD), &mut buf)
        .map_err(|_| CryptoError("GCM"))?;
    let mut t = [0u8; 16];
    t.copy_from_slice(tag.as_ref());
    Ok((buf, t))
}

/// AES-256-GCM open with [`GCM_AAD`]; `None` when the tag doesn't match.
pub fn gcm_open(key: &[u8; 32], nonce: &[u8; 12], cipher: &[u8], tag: &[u8]) -> Option<Vec<u8>> {
    let k = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, key).ok()?);
    let mut buf = Vec::with_capacity(cipher.len() + tag.len());
    buf.extend_from_slice(cipher);
    buf.extend_from_slice(tag);
    let plain = k
        .open_in_place(Nonce::assume_unique_for_key(*nonce), Aad::from(GCM_AAD), &mut buf)
        .ok()?;
    Some(plain.to_vec())
}

pub fn hmac_sha256(key: &[u8], msg: &[u8]) -> [u8; 32] {
    let k = hmac::Key::new(hmac::HMAC_SHA256, key);
    let tag = hmac::sign(&k, msg);
    let mut out = [0u8; 32];
    out.copy_from_slice(tag.as_ref());
    out
}

pub fn md5_hex(s: &str) -> String {
    hex::encode(Md5::digest(s.as_bytes()))
}

/// A random P-256 key.
pub fn new_ec_key() -> SecretKey {
    loop {
        if let Ok(k) = SecretKey::from_slice(&rand::random::<[u8; 32]>()) {
            return k;
        }
    }
}

/// A public key as the uncompressed SEC1 point (65 bytes).
pub fn ec_public(key: &SecretKey) -> Vec<u8> {
    key.public_key().as_affine().to_uncompressed_point().to_vec()
}

/// A public key as the compressed SEC1 point (33 bytes).
pub fn ec_public_compressed(key: &PublicKey) -> Vec<u8> {
    key.to_sec1_point(true).as_bytes().to_vec()
}

/// The ECDH shared secret's X coordinate with a SEC1 public key
/// (compressed or not).
pub fn ecdh(key: &SecretKey, peer: &[u8]) -> Result<[u8; 32], CryptoError> {
    let peer = PublicKey::from_sec1_bytes(peer).map_err(|_| CryptoError("a P-256 public key"))?;
    let shared = p256::ecdh::diffie_hellman(key.to_nonzero_scalar(), peer.as_affine());
    let mut out = [0u8; 32];
    out.copy_from_slice(shared.raw_secret_bytes().as_slice());
    Ok(out)
}

/// A P-256 private key from its 32-byte scalar (hex, as `get_ciphers` gives it).
pub fn ec_key_from_hex(hex_key: &str) -> Result<SecretKey, CryptoError> {
    let bytes = hex::decode(hex_key.trim()).map_err(|_| CryptoError("a hex key"))?;
    SecretKey::from_slice(&bytes).map_err(|_| CryptoError("a P-256 private key"))
}

/// eufy's ECIES KDF: HMAC-SHA256 feedback under the label "ECIES".
pub fn eufy_kdf(shared: &[u8], len: usize) -> Vec<u8> {
    let label = b"ECIES";
    let mut out = Vec::with_capacity(len + 32);
    let mut t = label.to_vec();
    while out.len() < len {
        t = hmac_sha256(shared, &t).to_vec();
        let mut msg = t.clone();
        msg.extend_from_slice(label);
        out.extend_from_slice(&hmac_sha256(shared, &msg));
    }
    out.truncate(len);
    out
}

/// Opens an ECIES envelope: `ephemeral public (33, compressed) ‖ IV (16) ‖
/// ciphertext (48) [‖ HMAC (32)]` → the 48-byte plaintext (PKCS#7-stripped
/// when `pkcs7`). `None` on any failure: it never says why.
pub fn ecies_unwrap(envelope: &[u8], key: &SecretKey, with_mac: bool, pkcs7: bool) -> Option<Vec<u8>> {
    let need = 33 + 16 + 48 + if with_mac { 32 } else { 0 };
    if envelope.len() < need {
        return None;
    }
    let shared = ecdh(key, &envelope[..33]).ok()?;
    let kdf = eufy_kdf(&shared, 48);
    if with_mac {
        let mac = hmac_sha256(&kdf[16..48], &envelope[33..97]);
        if !aws_lc_rs::constant_time::verify_slices_are_equal(&mac, &envelope[97..129]).is_ok() {
            return None;
        }
    }
    let iv: [u8; 16] = envelope[33..49].try_into().ok()?;
    let mut plain = cbc_raw_decrypt(&kdf[..16], &iv, &envelope[49..97]).ok()?;
    if pkcs7 {
        let pad = *plain.last()? as usize;
        if (1..=16).contains(&pad) && plain[plain.len() - pad..].iter().all(|b| *b as usize == pad) {
            plain.truncate(plain.len() - pad);
        }
    }
    Some(plain)
}

/// The other side of [`ecies_unwrap`] (the fakes): `plain` is padded to 48
/// bytes (PKCS#7 when `pkcs7`, else zeros).
pub fn ecies_wrap(plain: &[u8], recipient: &PublicKey, with_mac: bool, pkcs7: bool) -> Vec<u8> {
    let eph = new_ec_key();
    let eph_pub = ec_public_compressed(&eph.public_key());
    let shared = ecdh(&eph, recipient.to_sec1_point(false).as_bytes()).expect("a valid key");
    let kdf = eufy_kdf(&shared, 48);
    let mut body = plain.to_vec();
    if pkcs7 {
        let pad = 48 - body.len();
        body.extend(std::iter::repeat_n(pad as u8, pad));
    } else {
        body.resize(48, 0);
    }
    let iv: [u8; 16] = rand::random();
    let ct = cbc_raw_encrypt(&kdf[..16], &iv, &body[..48]).expect("whole blocks");
    let mut out = eph_pub;
    out.extend_from_slice(&iv);
    out.extend_from_slice(&ct);
    if with_mac {
        let mac = hmac_sha256(&kdf[16..48], &out[33..97]);
        out.extend_from_slice(&mac);
    }
    out
}

/// The RSA-1024 key a live start sends its modulus of: the camera wraps
/// each keyframe's AES media key with it (PKCS#1 v1.5).
pub struct MediaKey {
    private: RsaPrivateKey,
}

impl std::fmt::Debug for MediaKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("MediaKey(..)")
    }
}

/// rand_core 0.6's traits (what `rsa` 0.9 takes) over `rand`'s generator.
struct Rng;

impl rsa::rand_core::RngCore for Rng {
    fn next_u32(&mut self) -> u32 {
        rand::random()
    }
    fn next_u64(&mut self) -> u64 {
        rand::random()
    }
    fn fill_bytes(&mut self, dest: &mut [u8]) {
        for chunk in dest.chunks_mut(32) {
            let r: [u8; 32] = rand::random();
            chunk.copy_from_slice(&r[..chunk.len()]);
        }
    }
    fn try_fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), rsa::rand_core::Error> {
        self.fill_bytes(dest);
        Ok(())
    }
}

impl rsa::rand_core::CryptoRng for Rng {}

impl MediaKey {
    /// A new key: slow in a debug build (a second or two), so made once
    /// per driver in a blocking task.
    pub fn generate() -> Result<Self, CryptoError> {
        let private = RsaPrivateKey::new(&mut Rng, 1024).map_err(|_| CryptoError("RSA key"))?;
        Ok(Self { private })
    }

    /// The modulus, hex, as the live start's `encryptkey`/`key` carries it.
    pub fn modulus_hex(&self) -> String {
        hex::encode(self.private.n().to_bytes_be())
    }

    /// The media key from its 128-byte RSA wrapping.
    pub fn unwrap(&self, wrapped: &[u8]) -> Option<Vec<u8>> {
        self.private.decrypt(Pkcs1v15Encrypt, wrapped).ok()
    }
}

/// Wraps `key` for a modulus (hex) with e = 65537 (the fakes).
pub fn rsa_wrap(modulus_hex: &str, key: &[u8]) -> Result<Vec<u8>, CryptoError> {
    let n = BigUint::from_bytes_be(&hex::decode(modulus_hex).map_err(|_| CryptoError("a hex modulus"))?);
    let public = RsaPublicKey::new(n, BigUint::from(65537u32)).map_err(|_| CryptoError("an RSA key"))?;
    public.encrypt(&mut Rng, Pkcs1v15Encrypt, key).map_err(|_| CryptoError("RSA"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aes_round_trips() {
        let key = [7u8; 16];
        let mut block = *b"0123456789abcdef0123456789abcdef";
        ecb_encrypt(&key, &mut block).unwrap();
        assert_ne!(&block, b"0123456789abcdef0123456789abcdef");
        ecb_decrypt(&key, &mut block).unwrap();
        assert_eq!(&block, b"0123456789abcdef0123456789abcdef");
        let iv = [3u8; 16];
        let ct = cbc_encrypt(&key, &iv, b"hello").unwrap();
        assert_eq!(ct.len(), 16);
        assert_eq!(cbc_decrypt(&key, &iv, &ct).unwrap(), b"hello");
        let raw = cbc_raw_encrypt(&key, &iv, &[9u8; 32]).unwrap();
        assert_eq!(cbc_raw_decrypt(&key, &iv, &raw).unwrap(), vec![9u8; 32]);
        let k32 = [5u8; 32];
        let (ct, tag) = gcm_seal(&k32, &[1; 12], b"frame").unwrap();
        assert_eq!(gcm_open(&k32, &[1; 12], &ct, &tag).unwrap(), b"frame");
        assert!(gcm_open(&k32, &[2; 12], &ct, &tag).is_none());
    }

    #[test]
    fn ecies_round_trips_with_and_without_mac() {
        let station = new_ec_key();
        let key: Vec<u8> = (0..32).collect();
        for (mac, pkcs7) in [(false, false), (true, true)] {
            let env = ecies_wrap(&key, &station.public_key(), mac, pkcs7);
            assert_eq!(env.len(), if mac { 129 } else { 97 });
            let plain = ecies_unwrap(&env, &station, mac, pkcs7).unwrap();
            assert_eq!(&plain[..32], &key[..]);
            let other = new_ec_key();
            let wrong = ecies_unwrap(&env, &other, mac, pkcs7);
            if mac {
                assert!(wrong.is_none());
            } else {
                assert_ne!(wrong.map(|p| p[..32].to_vec()), Some(key.clone()));
            }
        }
    }

    #[test]
    fn rsa_media_keys_round_trip() {
        let k = MediaKey::generate().unwrap();
        assert_eq!(k.modulus_hex().len(), 256);
        let wrapped = rsa_wrap(&k.modulus_hex(), &[4u8; 16]).unwrap();
        assert_eq!(wrapped.len(), 128);
        assert_eq!(k.unwrap(&wrapped).unwrap(), vec![4u8; 16]);
    }

    #[test]
    fn kdf_and_digests() {
        assert_eq!(eufy_kdf(&[1u8; 32], 48).len(), 48);
        assert_eq!(md5_hex(""), "d41d8cd98f00b204e9800998ecf8427e");
        // RFC 4231 test case 2.
        assert_eq!(
            hex::encode(hmac_sha256(b"Jefe", b"what do ya want for nothing?")),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        let a = new_ec_key();
        let b = new_ec_key();
        assert_eq!(ecdh(&a, &ec_public(&b)).unwrap(), ecdh(&b, &ec_public(&a)).unwrap());
    }
}
