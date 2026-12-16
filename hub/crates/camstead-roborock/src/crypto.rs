//! Roborock's "1.0" messages (go2rtc's `pkg/roborock/iot`, MIT;
//! python-roborock's `protocol.py`, Apache-2.0): `1.0`, a sequence, a
//! random, a timestamp, the protocol (101 a request, 102 an answer), the
//! length, the payload in AES-128-ECB under MD5(the timestamp's shuffled
//! hex + the device's local key + a salt), and a CRC-32 of all before it.
//! Also the cloud's Hawk signature and the MQTT login's derivation.

use aes::Aes128;
use aes::cipher::{BlockCipherDecrypt, BlockCipherEncrypt, KeyInit};
use base64::Engine as _;
use hmac::{Hmac, Mac};
use md5::{Digest, Md5};
use sha2::Sha256;

/// A request's protocol, and an answer's.
pub const REQUEST: u16 = 101;
pub const ANSWER: u16 = 102;

const SALT: &str = "TXdfu$jyZ#TZHsg4";

/// The timestamp's hex digits, shuffled as the vacuum expects.
pub fn encode_timestamp(i: u32) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let n = |shift: u32| HEX[((i >> shift) & 0xf) as usize];
    String::from_utf8(vec![n(8), n(4), n(16), n(0), n(24), n(20), n(28), n(12)]).expect("hex")
}

fn key(local_key: &str, timestamp: u32) -> [u8; 16] {
    Md5::digest(format!("{}{local_key}{SALT}", encode_timestamp(timestamp)).as_bytes()).into()
}

/// CRC-32 (IEEE 802.3, as zlib's).
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for b in data {
        crc ^= u32::from(*b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xedb8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

fn ecb_encrypt(plain: &[u8], key: &[u8; 16]) -> Vec<u8> {
    let cipher = Aes128::new(key.into());
    let pad = 16 - plain.len() % 16;
    let mut data = plain.to_vec();
    data.extend(std::iter::repeat_n(u8::try_from(pad).unwrap_or(16), pad));
    for block in data.as_chunks_mut::<16>().0 {
        let mut b = aes::Block::from(*block);
        cipher.encrypt_block(&mut b);
        block.copy_from_slice(&b);
    }
    data
}

fn ecb_decrypt(data: &[u8], key: &[u8; 16]) -> Option<Vec<u8>> {
    if data.is_empty() || !data.len().is_multiple_of(16) {
        return None;
    }
    let cipher = Aes128::new(key.into());
    let mut out = data.to_vec();
    for block in out.as_chunks_mut::<16>().0 {
        let mut b = aes::Block::from(*block);
        cipher.decrypt_block(&mut b);
        block.copy_from_slice(&b);
    }
    let pad = usize::from(*out.last()?);
    if pad == 0 || pad > 16 || pad > out.len() {
        return None;
    }
    out.truncate(out.len() - pad);
    Some(out)
}

/// One message, sealed for `local_key`.
pub fn seal(payload: &[u8], local_key: &str, seq: u32, random: u32, timestamp: u32, protocol: u16) -> Vec<u8> {
    let cipher = ecb_encrypt(payload, &key(local_key, timestamp));
    let size = u16::try_from(cipher.len()).unwrap_or(u16::MAX);
    let mut msg = Vec::with_capacity(23 + cipher.len());
    msg.extend_from_slice(b"1.0");
    msg.extend_from_slice(&seq.to_be_bytes());
    msg.extend_from_slice(&random.to_be_bytes());
    msg.extend_from_slice(&timestamp.to_be_bytes());
    msg.extend_from_slice(&protocol.to_be_bytes());
    msg.extend_from_slice(&size.to_be_bytes());
    msg.extend_from_slice(&cipher);
    let crc = crc32(&msg);
    msg.extend_from_slice(&crc.to_be_bytes());
    msg
}

/// A message opened: its protocol and payload (`None`: not one of these,
/// or not this key's).
pub fn open(msg: &[u8], local_key: &str) -> Option<(u16, Vec<u8>)> {
    if msg.len() < 23 || &msg[..3] != b"1.0" {
        return None;
    }
    let end = msg.len() - 4;
    if u32::from_be_bytes(msg[end..].try_into().ok()?) != crc32(&msg[..end]) {
        return None;
    }
    let timestamp = u32::from_be_bytes(msg[11..15].try_into().ok()?);
    let protocol = u16::from_be_bytes(msg[15..17].try_into().ok()?);
    let size = usize::from(u16::from_be_bytes(msg[17..19].try_into().ok()?));
    let body = msg.get(19..19usize.checked_add(size)?)?;
    Some((protocol, ecb_decrypt(body, &key(local_key, timestamp))?))
}

fn md5_hex(s: &str) -> String {
    hex::encode(Md5::digest(s.as_bytes()))
}

/// The MQTT login from the account's `rriot` (`u`, `s`, `k`).
pub fn mqtt_login(u: &str, s: &str, k: &str) -> (String, String) {
    let user = md5_hex(&format!("{u}:{k}"))[2..10].to_string();
    let pass = md5_hex(&format!("{s}:{k}"))[16..].to_string();
    (user, pass)
}

/// The pattern password as the vacuum takes it: MD5 of its digits.
pub fn pattern(digits: &str) -> String {
    md5_hex(digits.trim())
}

/// The Hawk header for a GET of `path` (python-roborock's
/// `_get_hawk_authentication`).
pub fn hawk(u: &str, s: &str, h: &str, path: &str, nonce: &str, ts: u64) -> String {
    let pre = format!("{u}:{s}:{nonce}:{ts}:{}::", md5_hex(path));
    let mut mac = Hmac::<Sha256>::new_from_slice(h.as_bytes()).expect("any key length");
    mac.update(pre.as_bytes());
    let mac = base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes());
    format!(r#"Hawk id="{u}",s="{s}",ts="{ts}",nonce="{nonce}",mac="{mac}""#)
}

/// The mac a Hawk header carries, checked (the fake's).
pub fn hawk_ok(header: &str, u: &str, s: &str, h: &str, path: &str) -> bool {
    let field = |name: &str| {
        header
            .split(&format!("{name}=\""))
            .nth(1)
            .and_then(|r| r.split('"').next())
            .map(str::to_string)
    };
    let (Some(id), Some(ts), Some(nonce)) = (field("id"), field("ts"), field("nonce")) else {
        return false;
    };
    let Ok(ts) = ts.parse::<u64>() else { return false };
    id == u && hawk(u, s, h, path, &nonce, ts) == header
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_timestamp_shuffles_as_go2rtc_does() {
        // Nibbles 8, 4, 16, 0, 24, 20, 28, 12 of 0x76543210.
        assert_eq!(encode_timestamp(0x7654_3210), "21406573");
    }

    #[test]
    fn crc32_is_zlibs() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
    }

    #[test]
    fn a_message_round_trips_only_with_its_key() {
        let msg = seal(br#"{"dps":{"101":"x"},"t":1}"#, "LocalKey12345678", 7, 99, 1_700_000_000, REQUEST);
        assert_eq!(&msg[..3], b"1.0");
        let (p, body) = open(&msg, "LocalKey12345678").unwrap();
        assert_eq!((p, body.as_slice()), (REQUEST, &br#"{"dps":{"101":"x"},"t":1}"#[..]));
        assert!(open(&msg, "AnotherKey000000").is_none_or(|(_, b)| b != br#"{"dps":{"101":"x"},"t":1}"#));
        let mut bad = msg.clone();
        bad[20] ^= 1;
        assert!(open(&bad, "LocalKey12345678").is_none(), "the CRC");
    }

    #[test]
    fn logins_and_signatures() {
        let (user, pass) = mqtt_login("u1", "s1", "k1");
        assert_eq!((user.len(), pass.len()), (8, 16));
        assert_eq!(pattern("1235"), md5_hex("1235"));
        let h = hawk("u1", "s1", "h1", "/user/homes/7", "abc", 1_700_000_000);
        assert!(h.starts_with(r#"Hawk id="u1",s="s1",ts="1700000000",nonce="abc",mac=""#), "{h}");
        assert!(hawk_ok(&h, "u1", "s1", "h1", "/user/homes/7"));
        assert!(!hawk_ok(&h, "u1", "s1", "h2", "/user/homes/7"));
    }
}
