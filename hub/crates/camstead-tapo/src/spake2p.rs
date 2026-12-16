//! SPAKE2+ on P-256 (RFC 9383's M and N points) and the password
//! transforms of Tapo's newest local login, "TPAP" (cameras that answer the
//! older login with `-40211`). Ported from pytapo's `transport/tpap`
//! (MIT), itself from freeKC's tapo-v4-protocol (MIT); see `NOTICE`.
//! `tests/fixtures/tpap_vector.json` is pytapo's own code run on fixed
//! inputs (`tests/fixtures/make_tpap_vector.py`), and the SHA-256-crypt
//! cases are Drepper's published ones.
//!
//! The camera keeps a verifier of the password; the exchange proves both
//! sides know it without either sending it, and gives the session's key.

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use hmac::{Hmac, KeyInit, Mac};
use p256::elliptic_curve::ops::{Reduce, ReduceNonZero};
use p256::elliptic_curve::sec1::{FromSec1Point, ToSec1Point};
use p256::{AffinePoint, FieldBytes, ProjectivePoint, Scalar, U256};
use serde_json::Value;
use sha2::{Digest, Sha256};

type HmacSha256 = Hmac<Sha256>;

/// RFC 9383's M and N for P-256 (compressed).
const M: &str = "02886e2f97ace46e55ba9dd7242579f2993b64e16ef3dcab95afd497333d8fa12f";
const N: &str = "03d8bbd6c639c62937b04d997f38c3770719c629d7014d49a24b4f98baa1292b49";
const CONTEXT_TAG: &[u8] = b"PAKE V1";

fn point(hex_str: &str) -> ProjectivePoint {
    let bytes = hex::decode(hex_str).expect("a constant");
    ProjectivePoint::from(AffinePoint::from_sec1_bytes(&bytes).expect("a point on the curve"))
}

fn encode(p: &ProjectivePoint) -> Vec<u8> {
    p.to_affine().to_uncompressed_point().to_vec()
}

/// A big-endian number of up to 64 bytes, modulo the group's order.
fn scalar_wide(bytes: &[u8]) -> Scalar {
    let two32 = Scalar::from(1u64 << 32);
    let two256 = (0..8).fold(Scalar::ONE, |acc, _| acc * two32);
    let mut acc = Scalar::ZERO;
    let mut rest = bytes;
    // The top bytes first, 32 at a time from the left (the last chunk may be short).
    let head = rest.len() % 32;
    if head > 0 {
        let mut fb = FieldBytes::default();
        fb[32 - head..].copy_from_slice(&rest[..head]);
        acc = <Scalar as Reduce<FieldBytes>>::reduce(&fb);
        rest = &rest[head..];
    }
    for chunk in rest.chunks(32) {
        let mut fb = FieldBytes::default();
        fb.copy_from_slice(chunk);
        acc = acc * two256 + <Scalar as Reduce<FieldBytes>>::reduce(&fb);
    }
    acc
}

fn hkdf(ikm: &[u8], salt: Option<&[u8]>, info: &[u8], len: usize) -> Vec<u8> {
    let zero = [0u8; 32];
    let mut prk = <HmacSha256 as KeyInit>::new_from_slice(salt.unwrap_or(&zero)).expect("any key");
    prk.update(ikm);
    let prk = prk.finalize().into_bytes();
    let mut out = Vec::with_capacity(len);
    let mut t: Vec<u8> = Vec::new();
    let mut i = 1u8;
    while out.len() < len {
        let mut m = <HmacSha256 as KeyInit>::new_from_slice(&prk).expect("any key");
        m.update(&t);
        m.update(info);
        m.update(&[i]);
        t = m.finalize().into_bytes().to_vec();
        out.extend_from_slice(&t);
        i += 1;
    }
    out.truncate(len);
    out
}

fn hmac(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut m = <HmacSha256 as KeyInit>::new_from_slice(key).expect("any key");
    m.update(data);
    m.finalize().into_bytes().to_vec()
}

fn len_prefixed(chunks: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::new();
    for c in chunks {
        out.extend_from_slice(&(c.len() as u64).to_le_bytes());
        out.extend_from_slice(c);
    }
    out
}

// ---------------------------------------------------------------- passwords

/// SHA-256-crypt (`$5$`, Drepper), as the Tapo app's `sha256Shadow`: salt
/// and rounds from `prefix`, the salt cut to 16 characters, and the whole
/// `$5$[rounds=N$]salt$hash` string back.
pub fn sha256_crypt(key: &str, prefix: &str) -> String {
    const B64: &[u8] = b"./0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
    const ORDER: [(usize, usize, usize); 10] = [
        (0, 10, 20),
        (21, 1, 11),
        (12, 22, 2),
        (3, 13, 23),
        (24, 4, 14),
        (15, 25, 5),
        (6, 16, 26),
        (27, 7, 17),
        (18, 28, 8),
        (9, 19, 29),
    ];
    let mut rest = prefix.strip_prefix("$5$").unwrap_or(prefix);
    let (mut rounds, mut explicit) = (5000u32, false);
    if let Some(r) = rest.strip_prefix("rounds=")
        && let Some((n, tail)) = r.split_once('$')
        && let Ok(n) = n.parse::<u64>()
    {
        rounds = n.clamp(1000, 999_999_999) as u32;
        rest = tail;
        explicit = true;
    }
    let end = rest.find('$').filter(|e| *e > 0).unwrap_or(rest.len());
    let salt: String = rest[..end].chars().take(16).collect();
    let (k, s) = (key.as_bytes(), salt.as_bytes());
    let repeat = |digest: &[u8], len: usize| -> Vec<u8> { digest.iter().copied().cycle().take(len).collect() };

    let b = Sha256::digest([k, s, k].concat());
    let mut a = Sha256::new();
    a.update(k);
    a.update(s);
    a.update(repeat(&b, k.len()));
    let mut n = k.len();
    while n > 0 {
        if n & 1 == 1 {
            a.update(b);
        } else {
            a.update(k);
        }
        n >>= 1;
    }
    let a = a.finalize();
    let p = repeat(&Sha256::digest(k.repeat(k.len())), k.len());
    let sb = repeat(&Sha256::digest(s.repeat(16 + usize::from(a[0]))), s.len());
    let mut c = a.to_vec();
    for i in 0..rounds {
        let mut h = Sha256::new();
        if i & 1 == 1 {
            h.update(&p);
        } else {
            h.update(&c);
        }
        if i % 3 != 0 {
            h.update(&sb);
        }
        if i % 7 != 0 {
            h.update(&p);
        }
        if i & 1 == 1 {
            h.update(&c);
        } else {
            h.update(&p);
        }
        c = h.finalize().to_vec();
    }
    let to64 = |mut v: u32, n: usize, out: &mut String| {
        for _ in 0..n {
            out.push(char::from(B64[(v & 0x3f) as usize]));
            v >>= 6;
        }
    };
    let mut enc = String::new();
    for (x, y, z) in ORDER {
        to64((u32::from(c[x]) << 16) | (u32::from(c[y]) << 8) | u32::from(c[z]), 4, &mut enc);
    }
    to64((u32::from(c[31]) << 8) | u32::from(c[30]), 3, &mut enc);
    let rounds_part = if explicit { format!("rounds={rounds}$") } else { String::new() };
    format!("$5${rounds_part}{salt}${enc}")
}

/// The SPAKE2+ credential the camera asked for in `pake_register`'s
/// `extra_crypt` (`password_shadow` with `passwd_id` 5 or 2), else the
/// passcode as it is.
pub fn apply_extra_crypt(passcode: &str, extra: &Value) -> Result<String, String> {
    if extra.is_null() || extra.as_object().is_some_and(|o| o.is_empty()) {
        return Ok(passcode.to_string());
    }
    let kind = extra["type"].as_str().unwrap_or("").to_ascii_lowercase();
    if kind != "password_shadow" {
        return Err(format!("unsupported extra_crypt {kind:?}"));
    }
    let params = &extra["params"];
    let id = params["passwd_id"]
        .as_i64()
        .or_else(|| params["passwd_id"].as_str().and_then(|s| s.parse().ok()))
        .unwrap_or(0);
    match id {
        5 => Ok(sha256_crypt(passcode, params["passwd_prefix"].as_str().unwrap_or(""))),
        2 => Ok(hex::encode(<sha1::Sha1 as sha1::Digest>::digest(passcode.as_bytes()))),
        n => Err(format!("unsupported password_shadow passwd_id {n}")),
    }
}

// ---------------------------------------------------------------- exchange

/// The client's side of one `pake_register` → `pake_share` exchange.
pub struct Client {
    /// Our share, SEC1 uncompressed.
    pub share: Vec<u8>,
    pub confirm: Vec<u8>,
    kcb: Vec<u8>,
    shared: Vec<u8>,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("spake2p::Client(<redacted>)")
    }
}

/// The verifier halves w0, w1 from a credential (PBKDF2-SHA256, 80 bytes).
fn verifier(credential: &str, salt: &[u8], iterations: u32) -> (Scalar, Scalar) {
    let mut dk = [0u8; 80];
    pbkdf2::pbkdf2_hmac::<Sha256>(credential.as_bytes(), salt, iterations, &mut dk);
    (scalar_wide(&dk[..40]), scalar_wide(&dk[40..]))
}

impl Client {
    /// From the register answer (`dev_salt`, `dev_share`, `dev_random`,
    /// `iterations`), our random, the credential, and our secret scalar's
    /// 32 random bytes.
    pub fn new(register: &Value, user_random: &[u8], credential: &str, random: &[u8; 32]) -> Result<Self, String> {
        let field = |k: &str| -> Result<Vec<u8>, String> {
            B64.decode(register[k].as_str().ok_or_else(|| format!("no {k}"))?)
                .map_err(|e| format!("{k}: {e}"))
        };
        let salt = field("dev_salt")?;
        let device_share = field("dev_share")?;
        let device_random = field("dev_random")?;
        let iterations = register["iterations"]
            .as_u64()
            .or_else(|| register["iterations"].as_str().and_then(|s| s.parse().ok()))
            .ok_or("no iterations")?;
        let iterations = u32::try_from(iterations).map_err(|_| "too many iterations")?;
        let (w0, w1) = verifier(credential, &salt, iterations);
        let y = AffinePoint::from_sec1_bytes(&device_share).map_err(|_| "the camera's share isn't a point")?;
        let y = ProjectivePoint::from(y);
        let x = <Scalar as ReduceNonZero<U256>>::reduce_nonzero(&U256::from_be_slice(random));
        let (m, n) = (point(M), point(N));
        let share = ProjectivePoint::GENERATOR * x + m * w0;
        let h = y - n * w0;
        if h == ProjectivePoint::IDENTITY {
            return Err("a degenerate share".into());
        }
        let (xb, yb) = (encode(&share), encode(&y));
        let context = Sha256::digest([CONTEXT_TAG, user_random, &device_random].concat());
        let transcript = len_prefixed(&[
            &context,
            b"",
            b"",
            &encode(&m),
            &encode(&n),
            &xb,
            &yb,
            &encode(&(h * x)),
            &encode(&(h * w1)),
            &w0.to_bytes(),
        ]);
        let ke = Sha256::digest(&transcript);
        let keys = hkdf(&ke, None, b"ConfirmationKeys", 64);
        Ok(Self {
            confirm: hmac(&keys[..32], &yb),
            kcb: keys[32..].to_vec(),
            shared: hkdf(&ke, None, b"SharedKey", 32),
            share: xb,
        })
    }

    /// Whether the camera's confirmation is right (it knows the password).
    pub fn device_confirmed(&self, device_confirm: &[u8]) -> bool {
        use subtle::ConstantTimeEq;
        hmac(&self.kcb, &self.share).ct_eq(device_confirm).into()
    }

    /// The session's AES-128-CCM key and the nonce's base.
    pub fn session_key(&self) -> ([u8; 16], [u8; 12]) {
        let key = hkdf(&self.shared, Some(b"tp-kdf-salt-aes128-key"), b"tp-kdf-info-aes128-key", 32);
        let nonce = hkdf(&self.shared, Some(b"tp-kdf-salt-aes128-iv"), b"tp-kdf-info-aes128-iv", 32);
        let mut k = [0u8; 16];
        k.copy_from_slice(&key[..16]);
        let mut iv = [0u8; 12];
        iv.copy_from_slice(&nonce[..12]);
        (k, iv)
    }
}

/// The device's side, for the tests' fake camera: its share and the
/// confirmation keys from a credential (the camera keeps the verifier).
pub mod device {
    use super::*;

    /// What a fake camera keeps and answers.
    pub struct Device {
        pub share: Vec<u8>,
        w0: Scalar,
        w1: Scalar,
        y: Scalar,
    }

    impl Device {
        pub fn new(credential: &str, salt: &[u8], iterations: u32, random: &[u8; 32]) -> Self {
            let (w0, w1) = verifier(credential, salt, iterations);
            let y = <Scalar as ReduceNonZero<U256>>::reduce_nonzero(&U256::from_be_slice(random));
            let share = ProjectivePoint::GENERATOR * y + point(N) * w0;
            Self {
                share: encode(&share),
                w0,
                w1,
                y,
            }
        }

        /// The client's share and confirmation: `None` when it doesn't
        /// check out (a wrong password), else the device's confirmation and
        /// the session's key and nonce.
        pub fn finish(
            &self,
            user_random: &[u8],
            device_random: &[u8],
            client_share: &[u8],
            client_confirm: &[u8],
        ) -> Option<(Vec<u8>, [u8; 16], [u8; 12])> {
            let x = ProjectivePoint::from(AffinePoint::from_sec1_bytes(client_share).ok()?);
            let (m, n) = (point(M), point(N));
            let l = ProjectivePoint::GENERATOR * self.w1;
            let z = (x - m * self.w0) * self.y;
            let v = l * self.y;
            let context = Sha256::digest([CONTEXT_TAG, user_random, device_random].concat());
            let transcript = len_prefixed(&[
                &context,
                b"",
                b"",
                &encode(&m),
                &encode(&n),
                client_share,
                &self.share,
                &encode(&z),
                &encode(&v),
                &self.w0.to_bytes(),
            ]);
            let ke = Sha256::digest(&transcript);
            let keys = hkdf(&ke, None, b"ConfirmationKeys", 64);
            if hmac(&keys[..32], &self.share) != client_confirm {
                return None;
            }
            let shared = hkdf(&ke, None, b"SharedKey", 32);
            let c = Client {
                share: client_share.to_vec(),
                confirm: Vec::new(),
                kcb: Vec::new(),
                shared,
            };
            let (key, nonce) = c.session_key();
            Some((hmac(&keys[32..], client_share), key, nonce))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_crypt_matches_drepper() {
        assert_eq!(
            sha256_crypt("Hello world!", "$5$saltstring"),
            "$5$saltstring$5B8vYYiY.CVt1RlTTf8KbXBH3hsxY/GNooZaBBGWEc5"
        );
        assert_eq!(
            sha256_crypt("Hello world!", "$5$rounds=10000$saltstringsaltstring"),
            "$5$rounds=10000$saltstringsaltst$3xv.VbSHBb41AL9AvLeujZkZRBAwqFMz2.opqey6IcA"
        );
        assert_eq!(
            sha256_crypt("This is just a test", "$5$rounds=5000$toolongsaltstring"),
            "$5$rounds=5000$toolongsaltstrin$Un/5jzAHMgOGZ5.mWJpuVolil07guHPvOW8mGRcvxa5"
        );
    }

    #[test]
    fn credentials_follow_the_extra_crypt() {
        assert_eq!(apply_extra_crypt("pw", &Value::Null).unwrap(), "pw");
        let sha1 = serde_json::json!({ "type": "password_shadow", "params": { "passwd_id": 2 } });
        assert_eq!(
            apply_extra_crypt("password", &sha1).unwrap(),
            "5baa61e4c9b93f3f0682250b6cf8331b7ee68fd8"
        );
        let crypt = serde_json::json!({ "type": "password_shadow", "params": { "passwd_id": 5, "passwd_prefix": "$5$saltstring" } });
        assert!(
            apply_extra_crypt("Hello world!", &crypt)
                .unwrap()
                .ends_with("5B8vYYiY.CVt1RlTTf8KbXBH3hsxY/GNooZaBBGWEc5")
        );
        assert!(apply_extra_crypt("x", &serde_json::json!({ "type": "other" })).is_err());
    }

    #[test]
    fn wide_numbers_reduce_like_python() {
        // 2^256 mod n, and a 40-byte number of all ones.
        let mut one_then_zeros = vec![0u8; 33];
        one_then_zeros[0] = 1;
        let r = scalar_wide(&one_then_zeros);
        assert_eq!(
            hex::encode(r.to_bytes()),
            "00000000ffffffff00000000000000004319055258e8617b0c46353d039cdaaf"
        );
        assert_eq!(scalar_wide(&[0, 0, 5]), Scalar::from(5u64));
    }

    #[test]
    fn both_sides_agree_and_a_wrong_password_doesnt() {
        let salt = b"0123456789abcdef";
        let device = device::Device::new("right", salt, 1000, &[7u8; 32]);
        let register = serde_json::json!({
            "dev_salt": B64.encode(salt),
            "dev_share": B64.encode(&device.share),
            "dev_random": B64.encode([3u8; 32]),
            "iterations": 1000,
        });
        let client = Client::new(&register, &[9u8; 32], "right", &[5u8; 32]).unwrap();
        let (confirm, key, nonce) = device.finish(&[9u8; 32], &[3u8; 32], &client.share, &client.confirm).unwrap();
        assert!(client.device_confirmed(&confirm));
        assert_eq!(client.session_key(), (key, nonce));
        let wrong = Client::new(&register, &[9u8; 32], "wrong", &[5u8; 32]).unwrap();
        assert!(device.finish(&[9u8; 32], &[3u8; 32], &wrong.share, &wrong.confirm).is_none());
    }
}
