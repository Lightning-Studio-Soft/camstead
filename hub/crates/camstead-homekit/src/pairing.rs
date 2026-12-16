//! Pairing with an accessory, as its controller (the hub):
//!
//! - **pair-setup** (once, with the setup code): SRP-6a proves both sides
//!   know the code, then each side's Ed25519 long-term public key and
//!   pairing id go across, encrypted and signed. The hub's keys are made
//!   per camera; the accessory's public key is pinned.
//! - **pair-verify** (every connection): an X25519 exchange signed with
//!   the long-term keys, giving the session's keys
//!   ([`crate::secure::Keys`]).
//! - **remove-pairing** (when the camera is removed from the hub).
//!
//! Facts from Apple's HAP specification (non-commercial version), go2rtc's
//! `pkg/hap` (MIT) and HomeKitADK (Apache-2.0); see NOTICE.

use std::fmt;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use bytes::BytesMut;
use thiserror::Error;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use crate::crypto::{self, Ephemeral, LongTermKey};
use crate::http::{self, Response};
use crate::secure::Keys;
use crate::srp;
use crate::tlv8::{Tlv, TlvBuf};

/// TLV8 types of the pairing messages.
pub mod tlv {
    pub const METHOD: u8 = 0;
    pub const IDENTIFIER: u8 = 1;
    pub const SALT: u8 = 2;
    pub const PUBLIC_KEY: u8 = 3;
    pub const PROOF: u8 = 4;
    pub const ENCRYPTED_DATA: u8 = 5;
    pub const STATE: u8 = 6;
    pub const ERROR: u8 = 7;
    pub const RETRY_DELAY: u8 = 8;
    pub const SIGNATURE: u8 = 10;
    pub const PERMISSIONS: u8 = 11;
}

/// Pairing methods.
pub mod method {
    pub const PAIR_SETUP: u8 = 0;
    pub const PAIR_SETUP_WITH_AUTH: u8 = 1;
    pub const ADD_PAIRING: u8 = 3;
    pub const REMOVE_PAIRING: u8 = 4;
    pub const LIST_PAIRINGS: u8 = 5;
}

/// The accessory's error codes.
pub mod code {
    pub const UNKNOWN: u8 = 1;
    pub const AUTHENTICATION: u8 = 2;
    pub const BACKOFF: u8 = 3;
    pub const MAX_PEERS: u8 = 4;
    pub const MAX_TRIES: u8 = 5;
    pub const UNAVAILABLE: u8 = 6;
    pub const BUSY: u8 = 7;
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PairError {
    /// Pair-setup: the accessory refused the setup code.
    #[error("the camera refused the setup code")]
    WrongCode,
    /// Pair-verify: the accessory doesn't know the hub (its pairing was
    /// removed, or the camera was reset).
    #[error("the camera doesn't know this hub any more (it was reset, or removed from it)")]
    NotPaired,
    /// Pair-setup: it has a controller already (Apple Home).
    #[error("the camera is paired with another controller: remove it from Apple Home first")]
    AlreadyPaired,
    /// It takes no more setup tries until it's reset.
    #[error("the camera refuses more setup tries until it's reset")]
    MaxTries,
    /// It wants a pause before the next try (seconds, when it said).
    #[error("the camera wants a pause before the next try")]
    Backoff(Option<u32>),
    #[error("the camera is busy pairing with someone else")]
    Busy,
    #[error("the camera has as many controllers as it takes")]
    MaxPeers,
    /// Another accessory answered (its pairing id).
    #[error("another accessory answers at this address ({0})")]
    WrongAccessory(String),
    /// The accessory's proof or signature didn't check out.
    #[error("the camera's identity didn't check out: {0}")]
    Untrusted(&'static str),
    #[error("the camera's answer made no sense: {0}")]
    Protocol(String),
    #[error("the camera didn't answer: {0}")]
    Io(String),
}

impl From<std::io::Error> for PairError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e.to_string())
    }
}

/// What the hub keeps for one accessory: its own controller id and key,
/// the accessory's id and pinned public key. Kept as the camera's password
/// (sealed in Phone only), never logged.
#[derive(Clone, PartialEq, Eq)]
pub struct Pairing {
    /// The hub's pairing id with this accessory (a UUID).
    pub controller: uuid::Uuid,
    /// The hub's Ed25519 seed.
    pub seed: [u8; 32],
    /// The accessory's pairing id (`AA:BB:CC:DD:EE:FF`).
    pub accessory: String,
    /// The accessory's Ed25519 public key, pinned at pair-setup.
    pub accessory_key: [u8; 32],
}

impl fmt::Debug for Pairing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pairing")
            .field("controller", &self.controller)
            .field("accessory", &self.accessory)
            .finish_non_exhaustive()
    }
}

/// The kept form's prefix.
const KEPT: &str = "hk1.";

impl Pairing {
    /// The hub's pairing id as HAP carries it (upper-case UUID).
    pub fn controller_id(&self) -> String {
        self.controller.hyphenated().to_string().to_uppercase()
    }

    pub fn key(&self) -> LongTermKey {
        LongTermKey::from_seed(&self.seed)
    }

    /// The form the hub keeps as the camera's password: `hk1.` and base64
    /// of the controller id, its seed, the accessory's key and id (six
    /// bytes when it's a MAC-style id, as HAP's are). 120 characters for
    /// such an id.
    pub fn encode(&self) -> String {
        let mut b = Vec::with_capacity(96);
        b.extend_from_slice(self.controller.as_bytes());
        b.extend_from_slice(&self.seed);
        b.extend_from_slice(&self.accessory_key);
        match mac_bytes(&self.accessory) {
            Some(m) => {
                b.push(0);
                b.extend_from_slice(&m);
            }
            None => {
                b.push(1);
                b.extend_from_slice(self.accessory.as_bytes());
            }
        }
        format!("{KEPT}{}", B64.encode(b))
    }

    /// A kept pairing; `None` for anything else (a setup code).
    pub fn decode(raw: &str) -> Option<Self> {
        let b = B64.decode(raw.trim().strip_prefix(KEPT)?).ok()?;
        if b.len() < 16 + 32 + 32 + 1 {
            return None;
        }
        let controller = uuid::Uuid::from_slice(&b[..16]).ok()?;
        let seed: [u8; 32] = b[16..48].try_into().ok()?;
        let accessory_key: [u8; 32] = b[48..80].try_into().ok()?;
        let accessory = match (b[80], &b[81..]) {
            (0, m) if m.len() == 6 => m.iter().map(|x| format!("{x:02X}")).collect::<Vec<_>>().join(":"),
            (1, s) if !s.is_empty() => String::from_utf8(s.to_vec()).ok()?,
            _ => return None,
        };
        Some(Self {
            controller,
            seed,
            accessory,
            accessory_key,
        })
    }
}

/// `AA:BB:CC:DD:EE:FF` as six bytes, when it's exactly that (upper case).
fn mac_bytes(id: &str) -> Option<[u8; 6]> {
    let parts: Vec<&str> = id.split(':').collect();
    if parts.len() != 6 {
        return None;
    }
    let mut out = [0u8; 6];
    for (i, p) in parts.iter().enumerate() {
        if p.len() != 2 || p.chars().any(|c| c.is_ascii_lowercase()) {
            return None;
        }
        out[i] = u8::from_str_radix(p, 16).ok()?;
    }
    Some(out)
}

/// The accessory's error as ours.
fn refusal(t: &Tlv, setup: bool) -> Option<PairError> {
    let e = t.u8(tlv::ERROR)?;
    Some(match e {
        code::AUTHENTICATION if setup => PairError::WrongCode,
        code::AUTHENTICATION => PairError::NotPaired,
        code::BACKOFF => PairError::Backoff(t.uint(tlv::RETRY_DELAY).map(|s| s.min(u64::from(u32::MAX)) as u32)),
        code::MAX_PEERS => PairError::MaxPeers,
        code::MAX_TRIES => PairError::MaxTries,
        code::UNAVAILABLE => PairError::AlreadyPaired,
        code::BUSY => PairError::Busy,
        other => PairError::Protocol(format!("error {other}")),
    })
}

/// One plain HTTP exchange on `stream` (pairing comes before encryption).
async fn post(stream: &mut TcpStream, host: &str, path: &str, body: &[u8]) -> Result<Tlv, PairError> {
    stream.write_all(&http::request("POST", path, host, Some(http::TLV8), body)).await?;
    let mut buf = BytesMut::with_capacity(1024);
    let r: Response = loop {
        if let Some(r) = http::parse_response(&mut buf).map_err(|e| PairError::Protocol(e.to_string()))? {
            break r;
        }
        let mut chunk = [0u8; 2048];
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            return Err(PairError::Io("the camera closed the connection".into()));
        }
        buf.extend_from_slice(&chunk[..n]);
    };
    if r.event || !(200..300).contains(&r.status) {
        // HAP-python answers 470 to a request made too early, but pairing
        // errors come as TLV8 in a 200; anything else is unexpected.
        return Err(PairError::Protocol(format!("HTTP {}", r.status)));
    }
    Tlv::decode(&r.body).map_err(|e| PairError::Protocol(e.to_string()))
}

fn expect_state(t: &Tlv, state: u8, setup: bool) -> Result<(), PairError> {
    if let Some(e) = refusal(t, setup) {
        return Err(e);
    }
    match t.u8(tlv::STATE) {
        Some(s) if s == state => Ok(()),
        s => Err(PairError::Protocol(format!("state {s:?}, not M{state}"))),
    }
}

/// Pair-setup with `code` (`123-45-678`) on a fresh connection to the
/// accessory. `with_auth`: the accessory has an MFi authentication chip
/// (its `ff` flag 1), which wants method 1. Returns the new pairing with
/// the accessory's id and key pinned.
pub async fn pair_setup(stream: &mut TcpStream, host: &str, code: &str, with_auth: bool) -> Result<Pairing, PairError> {
    // M1 → M2: the accessory's salt and SRP public key.
    let m1 = TlvBuf::new()
        .u8(tlv::STATE, 1)
        .u8(
            tlv::METHOD,
            if with_auth {
                method::PAIR_SETUP_WITH_AUTH
            } else {
                method::PAIR_SETUP
            },
        )
        .build();
    let m2 = post(stream, host, "/pair-setup", &m1).await?;
    expect_state(&m2, 2, true)?;
    let salt = m2.get(tlv::SALT).ok_or_else(|| PairError::Protocol("M2 without a salt".into()))?;
    let b_pub = m2
        .get(tlv::PUBLIC_KEY)
        .ok_or_else(|| PairError::Protocol("M2 without a key".into()))?;
    // M3 → M4: the proofs.
    let proof = srp::client(code.as_bytes(), salt, b_pub, crypto::random).map_err(|e| PairError::Protocol(e.to_string()))?;
    let m3 = TlvBuf::new()
        .u8(tlv::STATE, 3)
        .put(tlv::PUBLIC_KEY, &proof.public)
        .put(tlv::PROOF, &proof.proof)
        .build();
    let m4 = post(stream, host, "/pair-setup", &m3).await?;
    expect_state(&m4, 4, true)?;
    if m4.get(tlv::PROOF) != Some(proof.expected.as_slice()) {
        return Err(PairError::Untrusted("its SRP proof"));
    }
    // M5 → M6: long-term keys, both ways.
    let pairing_key = crypto::hkdf(&proof.key, "Pair-Setup-Encrypt-Salt", "Pair-Setup-Encrypt-Info");
    let controller = uuid::Uuid::new_v4();
    let seed = LongTermKey::new_seed();
    let ltk = LongTermKey::from_seed(&seed);
    let id = controller.hyphenated().to_string().to_uppercase();
    let x = crypto::hkdf(&proof.key, "Pair-Setup-Controller-Sign-Salt", "Pair-Setup-Controller-Sign-Info");
    let mut signed = x.to_vec();
    signed.extend_from_slice(id.as_bytes());
    signed.extend_from_slice(&ltk.public());
    let sub = TlvBuf::new()
        .put(tlv::IDENTIFIER, id.as_bytes())
        .put(tlv::PUBLIC_KEY, &ltk.public())
        .put(tlv::SIGNATURE, &ltk.sign(&signed))
        .build();
    let m5 = TlvBuf::new()
        .u8(tlv::STATE, 5)
        .put(
            tlv::ENCRYPTED_DATA,
            &crypto::seal(&pairing_key, crypto::named_nonce("PS-Msg05"), &[], &sub),
        )
        .build();
    let m6 = post(stream, host, "/pair-setup", &m5).await?;
    expect_state(&m6, 6, true)?;
    let sealed = m6
        .get(tlv::ENCRYPTED_DATA)
        .ok_or_else(|| PairError::Protocol("M6 without its data".into()))?;
    let plain = crypto::open(&pairing_key, crypto::named_nonce("PS-Msg06"), &[], sealed).ok_or(PairError::Untrusted("its M6"))?;
    let m6 = Tlv::decode(&plain).map_err(|e| PairError::Protocol(e.to_string()))?;
    let (Some(acc_id), Some(acc_key), Some(sig)) = (m6.get(tlv::IDENTIFIER), m6.get(tlv::PUBLIC_KEY), m6.get(tlv::SIGNATURE)) else {
        return Err(PairError::Protocol("M6 without the camera's id, key or signature".into()));
    };
    let acc_x = crypto::hkdf(&proof.key, "Pair-Setup-Accessory-Sign-Salt", "Pair-Setup-Accessory-Sign-Info");
    let mut signed = acc_x.to_vec();
    signed.extend_from_slice(acc_id);
    signed.extend_from_slice(acc_key);
    if !crypto::verify(acc_key, &signed, sig) {
        return Err(PairError::Untrusted("its signature"));
    }
    let accessory_key: [u8; 32] = acc_key
        .try_into()
        .map_err(|_| PairError::Protocol("a key that isn't 32 bytes".into()))?;
    let accessory = String::from_utf8(acc_id.to_vec()).map_err(|_| PairError::Protocol("an id that isn't text".into()))?;
    Ok(Pairing {
        controller,
        seed,
        accessory,
        accessory_key,
    })
}

/// Pair-verify on a fresh connection: the session's keys. The accessory
/// must be the pinned one.
pub async fn pair_verify(stream: &mut TcpStream, host: &str, pairing: &Pairing) -> Result<Keys, PairError> {
    let eph = Ephemeral::new();
    let m1 = TlvBuf::new().u8(tlv::STATE, 1).put(tlv::PUBLIC_KEY, &eph.public()).build();
    let m2 = post(stream, host, "/pair-verify", &m1).await?;
    expect_state(&m2, 2, false)?;
    let acc_pub = m2
        .get(tlv::PUBLIC_KEY)
        .ok_or_else(|| PairError::Protocol("M2 without a key".into()))?
        .to_vec();
    let shared = eph.agree(&acc_pub).ok_or(PairError::Untrusted("its session key"))?;
    let session = crypto::hkdf(&shared, "Pair-Verify-Encrypt-Salt", "Pair-Verify-Encrypt-Info");
    let sealed = m2
        .get(tlv::ENCRYPTED_DATA)
        .ok_or_else(|| PairError::Protocol("M2 without its data".into()))?;
    let plain = crypto::open(&session, crypto::named_nonce("PV-Msg02"), &[], sealed).ok_or(PairError::Untrusted("its M2"))?;
    let inner = Tlv::decode(&plain).map_err(|e| PairError::Protocol(e.to_string()))?;
    let (Some(id), Some(sig)) = (inner.get(tlv::IDENTIFIER), inner.get(tlv::SIGNATURE)) else {
        return Err(PairError::Protocol("M2 without the camera's id or signature".into()));
    };
    if id != pairing.accessory.as_bytes() {
        return Err(PairError::WrongAccessory(String::from_utf8_lossy(id).into_owned()));
    }
    let mut signed = acc_pub.clone();
    signed.extend_from_slice(id);
    signed.extend_from_slice(&eph.public());
    if !crypto::verify(&pairing.accessory_key, &signed, sig) {
        return Err(PairError::Untrusted("its signature (not the camera that was paired)"));
    }
    let cid = pairing.controller_id();
    let mut ours = eph.public().to_vec();
    ours.extend_from_slice(cid.as_bytes());
    ours.extend_from_slice(&acc_pub);
    let sub = TlvBuf::new()
        .put(tlv::IDENTIFIER, cid.as_bytes())
        .put(tlv::SIGNATURE, &pairing.key().sign(&ours))
        .build();
    let m3 = TlvBuf::new()
        .u8(tlv::STATE, 3)
        .put(
            tlv::ENCRYPTED_DATA,
            &crypto::seal(&session, crypto::named_nonce("PV-Msg03"), &[], &sub),
        )
        .build();
    let m4 = post(stream, host, "/pair-verify", &m3).await?;
    expect_state(&m4, 4, false)?;
    Ok(Keys::controller(&shared))
}

/// Remove-pairing's request for the hub's own pairing (sent on the
/// encrypted session).
pub fn remove_request(pairing: &Pairing) -> Vec<u8> {
    TlvBuf::new()
        .u8(tlv::STATE, 1)
        .u8(tlv::METHOD, method::REMOVE_PAIRING)
        .put(tlv::IDENTIFIER, pairing.controller_id().as_bytes())
        .build()
}

/// The accessory's answer to [`remove_request`].
pub fn removed(body: &[u8]) -> Result<(), PairError> {
    let t = Tlv::decode(body).map_err(|e| PairError::Protocol(e.to_string()))?;
    expect_state(&t, 2, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairing(accessory: &str) -> Pairing {
        Pairing {
            controller: uuid::Uuid::new_v4(),
            seed: LongTermKey::new_seed(),
            accessory: accessory.into(),
            accessory_key: LongTermKey::from_seed(&LongTermKey::new_seed()).public(),
        }
    }

    #[test]
    fn the_kept_form_round_trips_within_the_hubs_limit() {
        let p = pairing("0E:12:A7:C3:55:F0");
        let kept = p.encode();
        assert!(kept.starts_with("hk1.") && kept.len() <= 128, "{} characters", kept.len());
        assert_eq!(Pairing::decode(&kept), Some(p.clone()));
        assert_eq!(p.controller_id().len(), 36);
        assert_eq!(p.controller_id(), p.controller_id().to_uppercase());
        // Not MAC-style: kept as text.
        let odd = pairing("cam-7");
        assert_eq!(Pairing::decode(&odd.encode()), Some(odd));
        // A setup code, or garbage, isn't a pairing.
        for not in ["031-45-154", "hk1.", "hk1.!!", "", "X-HM://00GW95DQA7OSX"] {
            assert_eq!(Pairing::decode(not), None, "{not}");
        }
        // Never in a log line.
        assert!(!format!("{p:?}").contains(&hex::encode(p.seed)));
    }

    #[test]
    fn refusals_map_to_reasons() {
        let t = |e: u8| Tlv::decode(&TlvBuf::new().u8(tlv::STATE, 4).u8(tlv::ERROR, e).build()).unwrap();
        assert_eq!(refusal(&t(code::AUTHENTICATION), true), Some(PairError::WrongCode));
        assert_eq!(refusal(&t(code::AUTHENTICATION), false), Some(PairError::NotPaired));
        assert_eq!(refusal(&t(code::UNAVAILABLE), true), Some(PairError::AlreadyPaired));
        assert_eq!(refusal(&t(code::MAX_TRIES), true), Some(PairError::MaxTries));
        let backoff = Tlv::decode(&TlvBuf::new().u8(tlv::ERROR, code::BACKOFF).u16(tlv::RETRY_DELAY, 30).build()).unwrap();
        assert_eq!(refusal(&backoff, true), Some(PairError::Backoff(Some(30))));
    }
}
