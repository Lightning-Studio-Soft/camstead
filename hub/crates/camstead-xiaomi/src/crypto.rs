//! The ciphers Xiaomi's protocols use (ported from go2rtc's
//! `pkg/xiaomi/cloud.go` and `pkg/xiaomi/crypto/crypto.go`, MIT):
//!
//! - the cloud API: RC4 with 1024 bytes of keystream dropped, keyed by
//!   SHA-256(ssecurity ‖ nonce), and SHA-1 signatures over the request;
//! - miss: a NaCl box's precomputed key (X25519, then HSalsa20 with a zero
//!   nonce) between a fresh key pair of ours and the camera's, and ChaCha20
//!   (unauthenticated, an 8-byte nonce in front of each message).
//!
//! RC4, HSalsa20 and ChaCha20 are written out here (each checked against
//! its published vectors); X25519 and the hashes are aws-lc-rs's.

use aws_lc_rs::agreement::{self, PrivateKey, UnparsedPublicKey, X25519};
use aws_lc_rs::digest;

// ---------------------------------------------------------------- RC4

/// RC4 with the first 1024 bytes of keystream dropped, as Xiaomi's API uses
/// it: a fresh cipher for each value.
pub fn rc4_drop1024(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut s: [u8; 256] = std::array::from_fn(|i| i as u8);
    let mut j = 0u8;
    for i in 0..256 {
        j = j.wrapping_add(s[i]).wrapping_add(key[i % key.len()]);
        s.swap(i, usize::from(j));
    }
    let (mut i, mut j) = (0u8, 0u8);
    let mut next = || {
        i = i.wrapping_add(1);
        j = j.wrapping_add(s[usize::from(i)]);
        s.swap(usize::from(i), usize::from(j));
        s[usize::from(s[usize::from(i)].wrapping_add(s[usize::from(j)]))]
    };
    for _ in 0..1024 {
        next();
    }
    data.iter().map(|b| b ^ next()).collect()
}

/// SHA-256(ssecurity ‖ nonce): the key a request is encrypted with.
pub fn signed_nonce(ssecurity: &[u8], nonce: &[u8]) -> Vec<u8> {
    let mut ctx = digest::Context::new(&digest::SHA256);
    ctx.update(ssecurity);
    ctx.update(nonce);
    ctx.finish().as_ref().to_vec()
}

/// The SHA-1 signature over `POST&path&data=…[&rc4_hash__=…]&nonce`,
/// base64.
pub fn signature(method: &str, path: &str, data: &str, rc4_hash: Option<&str>, signed_nonce: &[u8]) -> String {
    use base64::Engine as _;
    let b64 = base64::engine::general_purpose::STANDARD;
    let mut s = format!("{method}&{path}&data={data}");
    if let Some(h) = rc4_hash {
        s.push_str("&rc4_hash__=");
        s.push_str(h);
    }
    s.push('&');
    s.push_str(&b64.encode(signed_nonce));
    b64.encode(digest::digest(&digest::SHA1_FOR_LEGACY_USE_ONLY, s.as_bytes()).as_ref())
}

/// Upper-case hex MD5 of the password: what the account login sends.
pub fn password_hash(password: &str) -> String {
    use md5::Digest as _;
    hex::encode_upper(md5::Md5::digest(password.as_bytes()))
}

// ---------------------------------------------------------------- miss

/// A fresh X25519 key pair: (public, private).
pub fn key_pair() -> Result<([u8; 32], PrivateKey), String> {
    let private = PrivateKey::generate(&X25519).map_err(|_| "no key pair".to_string())?;
    let public = private.compute_public_key().map_err(|_| "no public key".to_string())?;
    let public: [u8; 32] = public.as_ref().try_into().map_err(|_| "public key length".to_string())?;
    Ok((public, private))
}

/// A private key from its 32 bytes (the fakes' cameras keep theirs).
pub fn private_key(bytes: &[u8]) -> Result<PrivateKey, String> {
    PrivateKey::from_private_key(&X25519, bytes).map_err(|_| "bad private key".to_string())
}

/// NaCl's `crypto_box_beforenm`: HSalsa20 of the X25519 secret with a zero
/// nonce. The key every miss message is encrypted with.
pub fn shared_key(private: &PrivateKey, peer_public: &[u8]) -> Result<[u8; 32], String> {
    let secret = agreement::agree(private, UnparsedPublicKey::new(&X25519, peer_public), "bad public key", |s| {
        <[u8; 32]>::try_from(s).map_err(|_| "secret length")
    })
    .map_err(str::to_string)?;
    Ok(hsalsa20(&secret, &[0; 16]))
}

fn quarter(x: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize) {
    x[b] ^= x[a].wrapping_add(x[d]).rotate_left(7);
    x[c] ^= x[b].wrapping_add(x[a]).rotate_left(9);
    x[d] ^= x[c].wrapping_add(x[b]).rotate_left(13);
    x[a] ^= x[d].wrapping_add(x[c]).rotate_left(18);
}

/// HSalsa20 (as NaCl uses it): Salsa20's 20 rounds over the key and a
/// 16-byte input, without the final addition, words 0, 5, 10, 15, 6, 7,
/// 8, 9 out.
pub fn hsalsa20(key: &[u8; 32], input: &[u8; 16]) -> [u8; 32] {
    let w = |b: &[u8], i: usize| u32::from_le_bytes([b[i * 4], b[i * 4 + 1], b[i * 4 + 2], b[i * 4 + 3]]);
    let mut x = [0u32; 16];
    x[0] = 0x6170_7865;
    x[5] = 0x3320_646e;
    x[10] = 0x7962_2d32;
    x[15] = 0x6b20_6574;
    for i in 0..4 {
        x[1 + i] = w(key, i);
        x[11 + i] = w(key, 4 + i);
        x[6 + i] = w(input, i);
    }
    for _ in 0..10 {
        quarter(&mut x, 0, 4, 8, 12);
        quarter(&mut x, 5, 9, 13, 1);
        quarter(&mut x, 10, 14, 2, 6);
        quarter(&mut x, 15, 3, 7, 11);
        quarter(&mut x, 0, 1, 2, 3);
        quarter(&mut x, 5, 6, 7, 4);
        quarter(&mut x, 10, 11, 8, 9);
        quarter(&mut x, 15, 12, 13, 14);
    }
    let mut out = [0u8; 32];
    for (k, i) in [0, 5, 10, 15, 6, 7, 8, 9].into_iter().enumerate() {
        out[k * 4..k * 4 + 4].copy_from_slice(&x[i].to_le_bytes());
    }
    out
}

fn chacha_block(key: &[u8; 32], counter: u32, nonce: &[u8; 12]) -> [u8; 64] {
    let w = |b: &[u8], i: usize| u32::from_le_bytes([b[i * 4], b[i * 4 + 1], b[i * 4 + 2], b[i * 4 + 3]]);
    let mut s = [0u32; 16];
    s[..4].copy_from_slice(&[0x6170_7865, 0x3320_646e, 0x7962_2d32, 0x6b20_6574]);
    for i in 0..8 {
        s[4 + i] = w(key, i);
    }
    s[12] = counter;
    for i in 0..3 {
        s[13 + i] = w(nonce, i);
    }
    let mut x = s;
    let qr = |x: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize| {
        x[a] = x[a].wrapping_add(x[b]);
        x[d] = (x[d] ^ x[a]).rotate_left(16);
        x[c] = x[c].wrapping_add(x[d]);
        x[b] = (x[b] ^ x[c]).rotate_left(12);
        x[a] = x[a].wrapping_add(x[b]);
        x[d] = (x[d] ^ x[a]).rotate_left(8);
        x[c] = x[c].wrapping_add(x[d]);
        x[b] = (x[b] ^ x[c]).rotate_left(7);
    };
    for _ in 0..10 {
        qr(&mut x, 0, 4, 8, 12);
        qr(&mut x, 1, 5, 9, 13);
        qr(&mut x, 2, 6, 10, 14);
        qr(&mut x, 3, 7, 11, 15);
        qr(&mut x, 0, 5, 10, 15);
        qr(&mut x, 1, 6, 11, 12);
        qr(&mut x, 2, 7, 8, 13);
        qr(&mut x, 3, 4, 9, 14);
    }
    let mut out = [0u8; 64];
    for i in 0..16 {
        out[i * 4..i * 4 + 4].copy_from_slice(&x[i].wrapping_add(s[i]).to_le_bytes());
    }
    out
}

/// ChaCha20 (RFC 8439) from block `counter`, XORed over `data`.
pub fn chacha20(key: &[u8; 32], nonce: &[u8; 12], counter: u32, data: &mut [u8]) {
    for (k, chunk) in data.chunks_mut(64).enumerate() {
        let block = chacha_block(key, counter.wrapping_add(k as u32), nonce);
        for (b, s) in chunk.iter_mut().zip(block) {
            *b ^= s;
        }
    }
}

/// A miss message as sent: 8 random bytes of nonce, then the ChaCha20 of
/// `plain` (the 12-byte nonce is four zero bytes and those eight).
pub fn seal(key: &[u8; 32], plain: &[u8]) -> Vec<u8> {
    let nonce8: [u8; 8] = rand::random();
    let mut out = Vec::with_capacity(plain.len() + 8);
    out.extend_from_slice(&nonce8);
    out.extend_from_slice(plain);
    let mut nonce = [0u8; 12];
    nonce[4..].copy_from_slice(&nonce8);
    chacha20(key, &nonce, 0, &mut out[8..]);
    out
}

/// What [`seal`] made, opened; `None` when it's shorter than its nonce.
pub fn open(key: &[u8; 32], sealed: &[u8]) -> Option<Vec<u8>> {
    if sealed.len() < 8 {
        return None;
    }
    let mut nonce = [0u8; 12];
    nonce[4..].copy_from_slice(&sealed[..8]);
    let mut out = sealed[8..].to_vec();
    chacha20(key, &nonce, 0, &mut out);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rc4_matches_rfc_6229() {
        // RFC 6229, key 0x0102030405 (40 bits): the keystream at offset
        // 1024 (as OpenSSL's rc4-40 gives it too).
        let ks = rc4_drop1024(&[1, 2, 3, 4, 5], &[0; 16]);
        assert_eq!(hex::encode(ks), "30abbcc7c20b01609f23ee2d5f6bb7df");
    }

    #[test]
    fn nacl_box_beforenm_vector() {
        // NaCl's crypto_box test: alicesk, bobpk → the precomputed key.
        let alice = private_key(&hex::decode("77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a").unwrap()).unwrap();
        let bob_pk = hex::decode("de9edb7d7b7dc1b4d35b61c2ece435373f8343c85b78674dadfc7e146f882b4f").unwrap();
        let k = shared_key(&alice, &bob_pk).unwrap();
        assert_eq!(hex::encode(k), "1b27556473e985d462cd51197a9a46c76009549eac6474f206c4ee0844f68389");
    }

    #[test]
    fn chacha20_matches_rfc_8439() {
        // RFC 8439 §2.4.2: the sunscreen text, counter 1.
        let key: [u8; 32] = std::array::from_fn(|i| i as u8);
        let nonce = [0, 0, 0, 0, 0, 0, 0, 0x4a, 0, 0, 0, 0];
        let mut text =
            b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.".to_vec();
        chacha20(&key, &nonce, 1, &mut text);
        assert_eq!(hex::encode(&text[..16]), "6e2e359a2568f98041ba0728dd0d6981");
        assert_eq!(hex::encode(&text[text.len() - 4..]), "5e42874d");
    }

    #[test]
    fn miss_messages_open_with_the_other_side_s_key() {
        let (a_pub, a) = key_pair().unwrap();
        let (b_pub, b) = key_pair().unwrap();
        let ka = shared_key(&a, &b_pub).unwrap();
        let kb = shared_key(&b, &a_pub).unwrap();
        assert_eq!(ka, kb);
        let sealed = seal(&ka, b"{\"videoquality\":2}");
        assert_eq!(sealed.len(), 8 + 18);
        assert_eq!(open(&kb, &sealed).unwrap(), b"{\"videoquality\":2}");
        assert!(open(&kb, &[1, 2]).is_none());
    }

    #[test]
    fn cloud_signatures() {
        assert_eq!(password_hash("password"), "5F4DCC3B5AA765D61D8327DEB882CF99");
        let n = signed_nonce(b"sec", b"nonce");
        assert_eq!(n.len(), 32);
        // Deterministic: the same inputs, the same signature.
        let a = signature("POST", "/v2/x", "{}", None, &n);
        assert_eq!(a, signature("POST", "/v2/x", "{}", None, &n));
        assert_ne!(a, signature("POST", "/v2/x", "{}", Some(&a), &n));
        assert_eq!(rc4_drop1024(&n, &rc4_drop1024(&n, b"hello")), b"hello");
    }
}
