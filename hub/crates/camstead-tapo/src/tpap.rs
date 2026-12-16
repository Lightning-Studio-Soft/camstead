//! TPAP, the local login of Tapo's newest firmware (pytapo's `transport/tpap`,
//! MIT; the protocol from freeKC's tapo-v4-protocol, MIT): cameras that say
//! so in `login`'s `discover` answer (`tpap.pake` has 2), or that refuse the
//! older login with `-40211`.
//!
//! `pake_register` gives the camera's salt, share and iterations; SPAKE2+
//! ([`crate::spake2p`]) proves the password both ways in `pake_share`, which
//! answers the session's `stok`. Requests then go AES-128-CCM to
//! `/stok=<stok>/ds`: a 4-byte sequence number, the sealed JSON and its tag;
//! the nonce is the session's first 8 bytes and the sequence number.
//!
//! The passcode is the password's MD5 (lower-case hex) or SHA-256
//! (upper-case), in the app's order. A first login may try both; the one
//! that worked is kept with the camera, so later logins send one.

use std::time::Duration;

use aes::Aes128;
use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use ccm::aead::{Aead, KeyInit, Payload};
use ccm::consts::{U12, U16};
use serde_json::{Value, json};
use tokio::time::Instant;
use tracing::debug;

use crate::api::Api;
use crate::client::{Error, Timing, codes};
use crate::crypto::{md5_hex, sha256_upper};
use crate::spake2p::{Client, apply_extra_crypt};

type Cipher = ccm::Ccm<Aes128, U16, U12>;

/// A logged-in TPAP session.
pub struct Session {
    pub stok: String,
    key: [u8; 16],
    nonce: [u8; 12],
    seq: u32,
    expires: Instant,
    /// Which passcode worked (0 MD5, 1 SHA-256).
    pub passcode: usize,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("tpap::Session").field("seq", &self.seq).finish_non_exhaustive()
    }
}

/// The user (`admin`), hashed as the app does (`user_hash_type` 1: SHA-256).
fn username(user: &str, user_hash_type: Option<i64>) -> String {
    if user_hash_type == Some(1) {
        sha256_upper(user.as_bytes())
    } else {
        md5_hex(user.as_bytes())
    }
}

fn passcodes(password: &str) -> [String; 2] {
    [md5_hex(password.as_bytes()), sha256_upper(password.as_bytes())]
}

/// Logs in: `pake_register` then `pake_share`, with the passcode that
/// worked before (`known`), else each in the app's order.
pub async fn login_with(
    api: &Api,
    password: &str,
    _timing: &Timing,
    known: Option<usize>,
    user_hash_type: Option<i64>,
) -> Result<Session, Error> {
    let codes_list = passcodes(password);
    let order: Vec<usize> = match known {
        Some(i) => vec![i.min(1)],
        None => vec![0, 1],
    };
    for index in order {
        match exchange(api, &codes_list[index], user_hash_type).await {
            Ok((mut s, _)) => {
                s.passcode = index;
                return Ok(s);
            }
            // Only a refused passcode is worth the other one.
            Err(Error::Refused) => continue,
            Err(e) => return Err(e),
        }
    }
    Err(Error::Refused)
}

async fn exchange(api: &Api, passcode: &str, user_hash_type: Option<i64>) -> Result<(Session, ()), Error> {
    let mut user_random = [0u8; 32];
    rand::fill(&mut user_random);
    let register = api
        .tpap_step(json!({
            "sub_method": "pake_register",
            "username": username(api.user(), user_hash_type),
            "user_random": B64.encode(user_random),
            "cipher_suites": [1],
            "encryption": ["aes_128_ccm"],
            "passcode_type": "userpw",
        }))
        .await?;
    let Some(result) = register.get("result").filter(|r| r.is_object()) else {
        return Err(Error::Declined(register["error_code"].as_i64().unwrap_or(-1)));
    };
    let credential = apply_extra_crypt(passcode, &result["extra_crypt"]).map_err(Error::Bad)?;
    let mut secret = [0u8; 32];
    rand::fill(&mut secret);
    let client = Client::new(result, &user_random, &credential, &secret).map_err(Error::Bad)?;
    let share = api
        .tpap_step(json!({
            "sub_method": "pake_share",
            "user_share": B64.encode(&client.share),
            "user_confirm": B64.encode(&client.confirm),
        }))
        .await?;
    let Some(result) = share.get("result").filter(|r| r.is_object()) else {
        return match share["error_code"].as_i64() {
            Some(codes::INVALID_STOK | codes::TPAP_FAILED) => Err(Error::Refused),
            Some(c) => Err(Error::Declined(c)),
            None => Err(Error::Bad("no answer to the share".into())),
        };
    };
    let confirm = result["dev_confirm"]
        .as_str()
        .and_then(|c| B64.decode(c).ok())
        .ok_or_else(|| Error::Bad("no confirmation".into()))?;
    if !client.device_confirmed(&confirm) {
        // The camera doesn't know this password (or isn't the camera).
        return Err(Error::Refused);
    }
    let (key, nonce) = client.session_key();
    let stok = result["stok"].as_str().ok_or_else(|| Error::Bad("no stok".into()))?;
    let seq = result["start_seq"]
        .as_u64()
        .or_else(|| result["start_seq"].as_str().and_then(|s| s.parse().ok()))
        .ok_or_else(|| Error::Bad("no start_seq".into()))?;
    let expired = result["expired"].as_u64().filter(|e| *e > 0).unwrap_or(3600);
    debug!(camera = %api.host(), "logged in (tpap)");
    Ok((
        Session {
            stok: stok.to_string(),
            key,
            nonce,
            seq: seq as u32,
            expires: Instant::now() + Duration::from_secs(expired),
            passcode: 0,
        },
        (),
    ))
}

fn nonce_for(base: &[u8; 12], seq: u32) -> [u8; 12] {
    let mut n = [0u8; 12];
    n[..8].copy_from_slice(&base[..8]);
    n[8..].copy_from_slice(&seq.to_be_bytes());
    n
}

/// Seals `payload` with sequence number `seq` (the camera does the same).
pub fn seal(key: &[u8; 16], base: &[u8; 12], seq: u32, payload: &[u8]) -> Vec<u8> {
    let cipher = Cipher::new(key.into());
    let nonce = nonce_for(base, seq);
    let sealed = cipher
        .encrypt((&nonce).into(), Payload { msg: payload, aad: b"" })
        .expect("CCM takes any message this size");
    let mut out = seq.to_be_bytes().to_vec();
    out.extend_from_slice(&sealed);
    out
}

/// Opens a sealed message: its sequence number and the plain text.
pub fn open(key: &[u8; 16], base: &[u8; 12], raw: &[u8]) -> Option<(u32, Vec<u8>)> {
    if raw.len() < 20 {
        return None;
    }
    let seq = u32::from_be_bytes([raw[0], raw[1], raw[2], raw[3]]);
    let cipher = Cipher::new(key.into());
    let plain = cipher
        .decrypt((&nonce_for(base, seq)).into(), Payload { msg: &raw[4..], aad: b"" })
        .ok()?;
    Some((seq, plain))
}

/// One request on the session. A session that ended (its time, or the
/// camera says so) answers `-40401`, which logs in again.
pub async fn send(api: &Api, session: &mut Session, body: &Value) -> Result<Value, Error> {
    if Instant::now() >= session.expires {
        return Ok(json!({ "error_code": codes::INVALID_STOK }));
    }
    let seq = session.seq;
    session.seq = session.seq.wrapping_add(1);
    let sealed = seal(&session.key, &session.nonce, seq, body.to_string().as_bytes());
    let raw = api.tpap_post(&session.stok, sealed).await?;
    if raw.first() == Some(&b'{') {
        // Refused before decryption, in plain JSON.
        return serde_json::from_slice(&raw).map_err(|e| Error::Bad(e.to_string()));
    }
    let (_, plain) = open(&session.key, &session.nonce, &raw).ok_or_else(|| Error::Bad("a reply that doesn't open".into()))?;
    serde_json::from_slice(&plain).map_err(|e| Error::Bad(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sealed_messages_open_with_their_sequence_number() {
        let (key, base) = ([1u8; 16], [2u8; 12]);
        let sealed = seal(&key, &base, 77, b"{\"method\":\"multipleRequest\"}");
        assert_eq!(&sealed[..4], &77u32.to_be_bytes());
        assert_eq!(sealed.len(), 4 + 28 + 16);
        let (seq, plain) = open(&key, &base, &sealed).unwrap();
        assert_eq!((seq, plain.as_slice()), (77, &b"{\"method\":\"multipleRequest\"}"[..]));
        let mut tampered = sealed.clone();
        tampered[10] ^= 1;
        assert!(open(&key, &base, &tampered).is_none());
        assert_eq!(username("admin", Some(1)).len(), 64);
        assert_eq!(username("admin", None), "21232f297a57a5a743894a0e4a801fc3");
        // A Camera Account (probes only) is hashed the same way.
        assert_eq!(username("test", None), "098f6bcd4621d373cade4e832627b4f6");
    }
}
