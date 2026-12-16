//! The two suites' keys and record protection (RFC 5246 §5 and §6.2.3, RFC
//! 5489, RFC 7905, RFC 6347 §4.1.2.1), on aws-lc-rs (HMAC-SHA-256,
//! ChaCha20-Poly1305, ECDH) and RustCrypto's AES-128-CBC.
//!
//! - `0xCCAC` `TLS_ECDHE_PSK_WITH_CHACHA20_POLY1305_SHA256` (RFC 7905): the
//!   key block gives 32-byte keys and 12-byte IVs; the nonce is the IV
//!   XORed with the record's epoch and sequence number, the additional data
//!   is that number, the type, the version and the plaintext's length. No
//!   explicit nonce on the wire.
//! - `0x00AE` `TLS_PSK_WITH_AES_128_CBC_SHA256` (RFC 5487): MAC-then-encrypt
//!   with HMAC-SHA-256 and a random explicit IV per record.

use aes::Aes128;
use aes::cipher::block_padding::NoPadding;
use aes::cipher::{BlockModeDecrypt, BlockModeEncrypt, KeyIvInit};
use aws_lc_rs::aead::{Aad, CHACHA20_POLY1305, LessSafeKey, Nonce, UnboundKey};
use aws_lc_rs::agreement::{self, PrivateKey, UnparsedPublicKey};
use aws_lc_rs::hmac;

/// A suite the TUTK cameras speak.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Suite {
    /// `TLS_ECDHE_PSK_WITH_CHACHA20_POLY1305_SHA256`: the camera's main
    /// channel (the hub is the client).
    EcdhePskChacha20,
    /// `TLS_PSK_WITH_AES_128_CBC_SHA256`: the talk channel (the camera is
    /// the client).
    PskAes128CbcSha256,
}

impl Suite {
    pub fn id(self) -> u16 {
        match self {
            Self::EcdhePskChacha20 => 0xccac,
            Self::PskAes128CbcSha256 => 0x00ae,
        }
    }

    pub fn from_id(id: u16) -> Option<Self> {
        match id {
            0xccac => Some(Self::EcdhePskChacha20),
            0x00ae => Some(Self::PskAes128CbcSha256),
            _ => None,
        }
    }

    pub fn ecdhe(self) -> bool {
        self == Self::EcdhePskChacha20
    }
}

/// A named group for ECDHE, as the ClientHello offers them (pion's order).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Curve {
    X25519,
    P256,
    P384,
}

impl Curve {
    pub const OFFERED: [Curve; 3] = [Curve::X25519, Curve::P256, Curve::P384];

    pub fn id(self) -> u16 {
        match self {
            Self::X25519 => 0x001d,
            Self::P256 => 0x0017,
            Self::P384 => 0x0018,
        }
    }

    pub fn from_id(id: u16) -> Option<Self> {
        Self::OFFERED.into_iter().find(|c| c.id() == id)
    }

    fn algorithm(self) -> &'static agreement::Algorithm {
        match self {
            Self::X25519 => &agreement::X25519,
            Self::P256 => &agreement::ECDH_P256,
            Self::P384 => &agreement::ECDH_P384,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CryptoError {
    #[error("a key couldn't be made")]
    Key,
    #[error("the peer's public key was refused")]
    PeerKey,
    #[error("a record didn't decrypt")]
    Decrypt,
}

/// An ephemeral ECDH key pair.
pub struct Ecdh {
    curve: Curve,
    private: PrivateKey,
}

impl Ecdh {
    pub fn new(curve: Curve) -> Result<Self, CryptoError> {
        Ok(Self {
            curve,
            private: PrivateKey::generate(curve.algorithm()).map_err(|_| CryptoError::Key)?,
        })
    }

    /// A key from its private bytes (the tests' vectors).
    pub fn from_private(curve: Curve, bytes: &[u8]) -> Result<Self, CryptoError> {
        Ok(Self {
            curve,
            private: PrivateKey::from_private_key(curve.algorithm(), bytes).map_err(|_| CryptoError::Key)?,
        })
    }

    pub fn curve(&self) -> Curve {
        self.curve
    }

    /// The public key as the key exchange sends it (X25519's 32 bytes, an
    /// uncompressed point for the NIST curves).
    pub fn public(&self) -> Result<Vec<u8>, CryptoError> {
        Ok(self.private.compute_public_key().map_err(|_| CryptoError::Key)?.as_ref().to_vec())
    }

    pub fn shared(&self, peer: &[u8]) -> Result<Vec<u8>, CryptoError> {
        agreement::agree(
            &self.private,
            UnparsedPublicKey::new(self.curve.algorithm(), peer),
            CryptoError::PeerKey,
            |z| Ok(z.to_vec()),
        )
    }
}

fn with_len16(out: &mut Vec<u8>, data: &[u8]) {
    out.extend_from_slice(&(data.len() as u16).to_be_bytes());
    out.extend_from_slice(data);
}

/// RFC 5489 §2: `other_secret` (the ECDH secret) and the PSK, each with a
/// 16-bit length.
pub fn ecdhe_psk_premaster(z: &[u8], psk: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + z.len() + psk.len());
    with_len16(&mut out, z);
    with_len16(&mut out, psk);
    out
}

/// RFC 4279 §2: as many zeros as the PSK is long, then the PSK.
pub fn psk_premaster(psk: &[u8]) -> Vec<u8> {
    ecdhe_psk_premaster(&vec![0; psk.len()], psk)
}

/// TLS 1.2's PRF with SHA-256 (RFC 5246 §5).
pub fn prf(secret: &[u8], label: &str, seed: &[u8], len: usize) -> Vec<u8> {
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret);
    let mut label_seed = label.as_bytes().to_vec();
    label_seed.extend_from_slice(seed);
    let mut a = hmac::sign(&key, &label_seed).as_ref().to_vec();
    let mut out = Vec::with_capacity(len + 32);
    while out.len() < len {
        let mut ctx = hmac::Context::with_key(&key);
        ctx.update(&a);
        ctx.update(&label_seed);
        out.extend_from_slice(ctx.sign().as_ref());
        a = hmac::sign(&key, &a).as_ref().to_vec();
    }
    out.truncate(len);
    out
}

pub fn master_secret(premaster: &[u8], client_random: &[u8; 32], server_random: &[u8; 32]) -> [u8; 48] {
    let mut seed = client_random.to_vec();
    seed.extend_from_slice(server_random);
    prf(premaster, "master secret", &seed, 48).try_into().expect("48 bytes")
}

/// `verify_data` of a Finished: 12 bytes over the handshake so far.
pub fn verify_data(master: &[u8; 48], label: &str, transcript: &[u8]) -> [u8; 12] {
    let hash = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, transcript);
    prf(master, label, hash.as_ref(), 12).try_into().expect("12 bytes")
}

/// One direction's record protection.
pub enum Protect {
    Chacha { key: LessSafeKey, iv: [u8; 12] },
    Cbc { mac: Box<hmac::Key>, key: [u8; 16] },
}

/// Both directions' record protection after the handshake.
pub struct Keys {
    pub write: Protect,
    pub read: Protect,
}

/// The key block of `suite` (RFC 5246 §6.3), split for `client` or the
/// server.
pub fn keys(
    suite: Suite,
    master: &[u8; 48],
    client_random: &[u8; 32],
    server_random: &[u8; 32],
    client: bool,
) -> Result<Keys, CryptoError> {
    let mut seed = server_random.to_vec();
    seed.extend_from_slice(client_random);
    let (mac_len, key_len, iv_len) = match suite {
        Suite::EcdhePskChacha20 => (0, 32, 12),
        Suite::PskAes128CbcSha256 => (32, 16, 16),
    };
    let block = prf(master, "key expansion", &seed, 2 * (mac_len + key_len + iv_len));
    let take = |at: &mut usize, n: usize| {
        let v = block[*at..*at + n].to_vec();
        *at += n;
        v
    };
    let mut at = 0;
    let (cm, sm) = (take(&mut at, mac_len), take(&mut at, mac_len));
    let (ck, sk) = (take(&mut at, key_len), take(&mut at, key_len));
    let (civ, siv) = (take(&mut at, iv_len), take(&mut at, iv_len));
    let make = |mac: &[u8], key: &[u8], iv: &[u8]| -> Result<Protect, CryptoError> {
        Ok(match suite {
            Suite::EcdhePskChacha20 => Protect::Chacha {
                key: LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, key).map_err(|_| CryptoError::Key)?),
                iv: iv.try_into().map_err(|_| CryptoError::Key)?,
            },
            Suite::PskAes128CbcSha256 => Protect::Cbc {
                mac: Box::new(hmac::Key::new(hmac::HMAC_SHA256, mac)),
                key: key.try_into().map_err(|_| CryptoError::Key)?,
            },
        })
    };
    let (client_side, server_side) = (make(&cm, &ck, &civ)?, make(&sm, &sk, &siv)?);
    Ok(if client {
        Keys {
            write: client_side,
            read: server_side,
        }
    } else {
        Keys {
            write: server_side,
            read: client_side,
        }
    })
}

/// The record's sequence number as TLS sees it: epoch and 48-bit sequence.
fn seq_num(epoch: u16, seq: u64) -> [u8; 8] {
    ((u64::from(epoch) << 48) | (seq & 0xffff_ffff_ffff)).to_be_bytes()
}

fn additional(epoch: u16, seq: u64, content_type: u8, len: usize) -> [u8; 13] {
    let mut a = [0u8; 13];
    a[..8].copy_from_slice(&seq_num(epoch, seq));
    a[8] = content_type;
    a[9] = 0xfe;
    a[10] = 0xfd;
    a[11..13].copy_from_slice(&(len as u16).to_be_bytes());
    a
}

impl Protect {
    /// The record's fragment, protected.
    pub fn seal(&self, epoch: u16, seq: u64, content_type: u8, plain: &[u8]) -> Vec<u8> {
        match self {
            Self::Chacha { key, iv } => {
                let mut nonce = *iv;
                for (n, s) in nonce[4..].iter_mut().zip(seq_num(epoch, seq)) {
                    *n ^= s;
                }
                let mut buf = plain.to_vec();
                key.seal_in_place_append_tag(
                    Nonce::assume_unique_for_key(nonce),
                    Aad::from(additional(epoch, seq, content_type, plain.len())),
                    &mut buf,
                )
                .expect("ChaCha20-Poly1305 seals any length here");
                buf
            }
            Self::Cbc { mac, key } => {
                let mut ctx = hmac::Context::with_key(mac);
                ctx.update(&additional(epoch, seq, content_type, plain.len()));
                ctx.update(plain);
                let tag = ctx.sign();
                let mut body = plain.to_vec();
                body.extend_from_slice(tag.as_ref());
                let pad = 15 - (body.len() % 16);
                body.extend(std::iter::repeat_n(pad as u8, pad + 1));
                let iv: [u8; 16] = rand::random();
                let enc = cbc::Encryptor::<Aes128>::new(&(*key).into(), &iv.into()).encrypt_padded_vec::<NoPadding>(&body);
                let mut out = iv.to_vec();
                out.extend_from_slice(&enc);
                out
            }
        }
    }

    /// The record's plaintext, or an error when it doesn't check.
    pub fn open(&self, epoch: u16, seq: u64, content_type: u8, fragment: &[u8]) -> Result<Vec<u8>, CryptoError> {
        match self {
            Self::Chacha { key, iv } => {
                if fragment.len() < 16 {
                    return Err(CryptoError::Decrypt);
                }
                let mut nonce = *iv;
                for (n, s) in nonce[4..].iter_mut().zip(seq_num(epoch, seq)) {
                    *n ^= s;
                }
                let mut buf = fragment.to_vec();
                let len = key
                    .open_in_place(
                        Nonce::assume_unique_for_key(nonce),
                        Aad::from(additional(epoch, seq, content_type, fragment.len() - 16)),
                        &mut buf,
                    )
                    .map_err(|_| CryptoError::Decrypt)?
                    .len();
                buf.truncate(len);
                Ok(buf)
            }
            Self::Cbc { mac, key } => {
                // IV, then at least the MAC and one padding byte, in blocks.
                if fragment.len() < 16 + 48 || !(fragment.len() - 16).is_multiple_of(16) {
                    return Err(CryptoError::Decrypt);
                }
                let (iv, body) = fragment.split_at(16);
                let iv: [u8; 16] = iv.try_into().expect("16 bytes");
                let plain = cbc::Decryptor::<Aes128>::new(&(*key).into(), &iv.into())
                    .decrypt_padded_vec::<NoPadding>(body)
                    .map_err(|_| CryptoError::Decrypt)?;
                let pad = usize::from(*plain.last().expect("not empty"));
                let good_pad = pad + 1 + 32 <= plain.len() && plain[plain.len() - 1 - pad..].iter().all(|b| usize::from(*b) == pad);
                // The MAC is checked whatever the padding said (as long as it fits).
                let cut = if good_pad { plain.len() - 1 - pad - 32 } else { plain.len() - 32 };
                let (data, tag) = (&plain[..cut], &plain[cut..cut + 32]);
                let mut ctx = hmac::Context::with_key(mac);
                ctx.update(&additional(epoch, seq, content_type, data.len()));
                ctx.update(data);
                let ok = aws_lc_rs::constant_time::verify_slices_are_equal(ctx.sign().as_ref(), tag).is_ok();
                if ok && good_pad {
                    Ok(data.to_vec())
                } else {
                    Err(CryptoError::Decrypt)
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    include!("../../tests/vectors/dtls.rs");

    fn h(s: &str) -> Vec<u8> {
        hex::decode(s).unwrap()
    }

    #[test]
    fn the_prf_matches_the_published_vector_and_pion() {
        // The TLS 1.2 PRF (SHA-256) test vector from the IETF TLS list,
        // which pion's PHash also gives.
        let (secret, label, seed, want) = PHASH;
        assert_eq!(hex::encode(prf(&h(secret), label, &h(seed), 100)), want);
        assert!(want.starts_with("e3f229ba727be17b8d122620557cd453"));
    }

    #[test]
    fn premaster_master_keys_and_finished_match_pion() {
        let (psk, private, peer_public, want_pre, want_master) = ECDHE_PSK;
        let ecdh = Ecdh::from_private(Curve::X25519, &h(private)).unwrap();
        let z = ecdh.shared(&h(peer_public)).unwrap();
        let pre = ecdhe_psk_premaster(&z, &h(psk));
        assert_eq!(hex::encode(&pre), want_pre);
        let (cr, sr) = RANDOMS;
        let (cr, sr): ([u8; 32], [u8; 32]) = (h(cr).try_into().unwrap(), h(sr).try_into().unwrap());
        let ms = master_secret(&pre, &cr, &sr);
        assert_eq!(hex::encode(ms), want_master);
        let (pskv, want_psk_pre) = PSK_PREMASTER;
        assert_eq!(hex::encode(psk_premaster(&h(pskv))), want_psk_pre);
        let transcript: Vec<u8> = (0..300).map(|i| (i * 7 + 3) as u8).collect();
        let (vc, vs) = VERIFY;
        assert_eq!(hex::encode(verify_data(&ms, "client finished", &transcript)), vc);
        assert_eq!(hex::encode(verify_data(&ms, "server finished", &transcript)), vs);
        // The key block, through what each side seals.
        let mut seed = sr.to_vec();
        seed.extend_from_slice(&cr);
        let block = prf(&ms, "key expansion", &seed, 2 * (32 + 12));
        let (ck, sk, civ, siv) = CHACHA_KEYS;
        assert_eq!(hex::encode(&block[..32]), ck);
        assert_eq!(hex::encode(&block[32..64]), sk);
        assert_eq!(hex::encode(&block[64..76]), civ);
        assert_eq!(hex::encode(&block[76..88]), siv);
        let cbc = prf(&ms, "key expansion", &seed, 2 * (32 + 16 + 16));
        let (cm, sm, cbk, sbk) = CBC_KEYS;
        assert_eq!(
            [&cbc[..32], &cbc[32..64], &cbc[64..80], &cbc[80..96]].map(hex::encode),
            [cm, sm, cbk, sbk]
        );
    }

    #[test]
    fn a_record_sealed_as_go2rtc_seals_it() {
        let (ms, (cr, sr)) = {
            let (psk, private, peer_public, _, _) = ECDHE_PSK;
            let z = Ecdh::from_private(Curve::X25519, &h(private))
                .unwrap()
                .shared(&h(peer_public))
                .unwrap();
            let (cr, sr) = RANDOMS;
            let (cr, sr): ([u8; 32], [u8; 32]) = (h(cr).try_into().unwrap(), h(sr).try_into().unwrap());
            (master_secret(&ecdhe_psk_premaster(&z, &h(psk)), &cr, &sr), (cr, sr))
        };
        let client = keys(Suite::EcdhePskChacha20, &ms, &cr, &sr, true).unwrap();
        let server = keys(Suite::EcdhePskChacha20, &ms, &cr, &sr, false).unwrap();
        let (plain, want) = RECORD;
        let sealed = client.write.seal(1, 5, 23, plain.as_bytes());
        // The vector is the whole record: its 13-byte header, then the fragment.
        assert_eq!(hex::encode(&sealed), &want[26..]);
        assert_eq!(server.read.open(1, 5, 23, &sealed).unwrap(), plain.as_bytes());
        assert!(server.read.open(1, 6, 23, &sealed).is_err(), "another sequence number");
    }

    #[test]
    fn cbc_records_round_trip_and_refuse_tampering() {
        let ms = [7u8; 48];
        let (cr, sr) = ([1u8; 32], [2u8; 32]);
        let client = keys(Suite::PskAes128CbcSha256, &ms, &cr, &sr, true).unwrap();
        let server = keys(Suite::PskAes128CbcSha256, &ms, &cr, &sr, false).unwrap();
        for n in [0usize, 1, 15, 16, 17, 100, 1000] {
            let plain: Vec<u8> = (0..n).map(|i| i as u8).collect();
            let sealed = server.write.seal(1, n as u64, 23, &plain);
            assert_eq!((sealed.len() - 16) % 16, 0);
            assert_eq!(client.read.open(1, n as u64, 23, &sealed).unwrap(), plain, "{n}");
            let mut bad = sealed.clone();
            let last = bad.len() - 1;
            bad[last] ^= 1;
            assert!(client.read.open(1, n as u64, 23, &bad).is_err());
            assert!(client.read.open(1, n as u64 + 1, 23, &sealed).is_err());
        }
    }

    #[test]
    fn ecdh_on_every_offered_curve() {
        for c in Curve::OFFERED {
            let (a, b) = (Ecdh::new(c).unwrap(), Ecdh::new(c).unwrap());
            assert_eq!(a.shared(&b.public().unwrap()).unwrap(), b.shared(&a.public().unwrap()).unwrap());
            assert_eq!(Curve::from_id(c.id()), Some(c));
        }
    }
}
