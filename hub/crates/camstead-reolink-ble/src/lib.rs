//! Reolink BLE Wi-Fi provisioning (an isolated vendor integration).
//!
//! Some Reolink cameras take their Wi-Fi over Bluetooth LE at first setup
//! instead of a QR code shown to the lens (the E1 Pro / E330 is one). This
//! crate is the protocol only: the TLV framing, the ECDH handshake, the key
//! derivation and the encrypted Wi-Fi command. It does no I/O — the phone
//! does the BLE transport and calls in through `camstead-embed`.
//!
//! The protocol is the one documented in `cmolson/reolink-provisioning`
//! (MIT, Christian Molson, 2026; see `NOTICE`), derived there from Reolink's
//! published firmware, not from Reolink's app. This is a clean Rust
//! implementation, checked against that project's published test vectors
//! (the tests below). No Reolink account or cloud is involved.
//!
//! Kept in its own crate so this reverse-engineered, vendor-specific piece
//! stays separable from the rest of the hub.

use aes::Aes128;
use base64::Engine;
use cfb_mode::cipher::KeyIvInit;
use p256::elliptic_curve::sec1::ToSec1Point;
use p256::{PublicKey, SecretKey};
use rand::Rng;
use serde::Serialize;
use sha2::{Digest, Sha256};
use thiserror::Error;

/// The GATT service a camera in setup mode offers.
pub const SERVICE_UUID: &str = "3d24bfff-0bcb-08bd-e5fc-0647025b2dce";
/// Its characteristic (write + notify; read isn't supported).
pub const CHARACTERISTIC_UUID: &str = "0000aaaa-0000-1000-8000-00805f9b34fb";
/// A camera advertises as `Reolink_<hash>`; filter a scan on this prefix,
/// since the advertisement doesn't carry the service UUID (PROTOCOL.md).
pub const NAME_PREFIX: &str = "Reolink_";

/// Wi-Fi command ids (the JSON `cmd` field).
pub mod cmd {
    /// Try the credentials, save them if they work. The one to use.
    pub const WIFI_TEST_AND_SET: u8 = 4;
}

const TLV_ENCRYPT_VERSION: u32 = 1;
const TLV_RANDOM1: u32 = 2;
const TLV_SERVER_PUBLIC_KEY: u32 = 3;
const TLV_RANDOM2: u32 = 4;
const TLV_CLIENT_PUBLIC_KEY: u32 = 5;
const TLV_MTU: u32 = 6;
const TLV_CONFIG_WIFI: u32 = 100001;

const ENCRYPT_VERSION: u32 = 1;
const PBKDF2_ITERATIONS: u32 = 10000;
const RANDOM_BYTES: usize = 64;
const POINT_BYTES: usize = 65; // 0x04 || X[32] || Y[32]

/// The default MTU to ask for in the hello.
pub const DEFAULT_MTU: u32 = 512;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum BleError {
    #[error("the camera's hello is missing {0}")]
    MissingTlv(&'static str),
    #[error("a {0} field was the wrong length")]
    BadLength(&'static str),
    #[error("the camera's public key is not on the curve")]
    BadPublicKey,
    #[error("couldn't derive a session key")]
    KeyDerivation,
    #[error("the reply didn't decrypt to a known answer")]
    BadReply,
    #[error("the Wi-Fi name, password or country is too long")]
    TooLong,
}

/// The advertised name of the camera with this P2P UID (the 16 characters
/// on the body, or `GetP2p` over HTTP): `Reolink_` + base64(sha256(uid))
/// truncated to 16. Lets the app match a scanned sticker to a camera in
/// setup mode without inverting the hash.
pub fn advertised_name(uid: &str) -> String {
    let digest = Sha256::digest(uid.as_bytes());
    let b64 = base64::engine::general_purpose::STANDARD.encode(digest);
    format!("{NAME_PREFIX}{}", &b64[..16])
}

fn le32(v: u32) -> [u8; 4] {
    v.to_le_bytes()
}

fn tlv(ty: u32, value: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + value.len());
    out.extend_from_slice(&le32(ty));
    out.extend_from_slice(&le32(value.len() as u32));
    out.extend_from_slice(value);
    out
}

/// Prepend the 4-byte little-endian length the transport reassembles on.
fn frame(payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + payload.len());
    out.extend_from_slice(&le32(payload.len() as u32));
    out.extend_from_slice(payload);
    out
}

fn parse_tlvs(buf: &[u8]) -> Vec<(u32, &[u8])> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 8 <= buf.len() {
        let ty = u32::from_le_bytes(buf[i..i + 4].try_into().unwrap());
        let len = u32::from_le_bytes(buf[i + 4..i + 8].try_into().unwrap()) as usize;
        let start = i + 8;
        if start + len > buf.len() {
            break;
        }
        out.push((ty, &buf[start..start + len]));
        i = start + len;
    }
    out
}

/// The first client write: the encryption version and the MTU we want. No
/// secrets yet, so it's the same every time.
pub fn client_hello(mtu: u32) -> Vec<u8> {
    let mut payload = tlv(TLV_ENCRYPT_VERSION, &le32(ENCRYPT_VERSION));
    payload.extend_from_slice(&tlv(TLV_MTU, &le32(mtu)));
    frame(&payload)
}

/// The camera's reply to the hello, reassembled by the transport.
pub struct ServerHello {
    pub random1: [u8; RANDOM_BYTES],
    pub server_pub: [u8; POINT_BYTES],
}

/// Pull `random1` and the camera's public key out of its reassembled hello
/// reply (the camera also echoes the version ack, which we ignore).
pub fn parse_server_hello(payload: &[u8]) -> Result<ServerHello, BleError> {
    let tlvs = parse_tlvs(payload);
    let find = |ty| tlvs.iter().find(|(t, _)| *t == ty).map(|(_, v)| *v);
    let random1 = find(TLV_RANDOM1).ok_or(BleError::MissingTlv("random1"))?;
    let server_pub = find(TLV_SERVER_PUBLIC_KEY).ok_or(BleError::MissingTlv("the public key"))?;
    Ok(ServerHello {
        random1: random1.try_into().map_err(|_| BleError::BadLength("random1"))?,
        server_pub: server_pub.try_into().map_err(|_| BleError::BadLength("the public key"))?,
    })
}

/// The AES-128-CFB key and IV for a session, once the handshake is done.
#[derive(Clone)]
pub struct Session {
    key: [u8; 16],
    iv: [u8; 16],
}

impl Session {
    /// The session as 32 bytes (key then IV), so the app can hand it back to
    /// read the camera's answer. Ephemeral: one provisioning only.
    pub fn to_bytes(&self) -> [u8; 32] {
        let mut out = [0u8; 32];
        out[..16].copy_from_slice(&self.key);
        out[16..].copy_from_slice(&self.iv);
        out
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, BleError> {
        let b: &[u8; 32] = bytes.try_into().map_err(|_| BleError::BadLength("the session"))?;
        Ok(Self {
            key: b[..16].try_into().unwrap(),
            iv: b[16..].try_into().unwrap(),
        })
    }
}

/// What a camera sends back for a config command, unframed: the encrypted
/// `TLV(100001, json)`. The camera's side of [`parse_reply`], for tests and
/// simulators.
pub fn seal_config(session: &Session, json: &[u8]) -> Vec<u8> {
    aes_cfb_encrypt(session, tlv(TLV_CONFIG_WIFI, json))
}

/// The two writes a session produces after the camera's hello: the client
/// auth (our random and public key), then the encrypted Wi-Fi command.
pub struct Provisioning {
    /// Write this first (`random2` and the client public key, plaintext).
    pub client_auth: Vec<u8>,
    /// Then this (the encrypted Wi-Fi config).
    pub wifi_command: Vec<u8>,
    /// For the optional encrypted reply; success is better judged by the
    /// camera appearing on the network (PROTOCOL.md).
    pub session: Session,
}

/// Derive the session from the camera's hello and our ephemeral secret, and
/// build the client-auth write. Deterministic: `client_priv` (a 32-byte
/// secp256r1 scalar) and `random2` are given, so the test vectors reproduce.
pub fn handshake(server: &ServerHello, client_priv: &[u8; 32], random2: &[u8; RANDOM_BYTES]) -> Result<(Vec<u8>, Session), BleError> {
    let secret = SecretKey::from_slice(client_priv).map_err(|_| BleError::KeyDerivation)?;
    let server_pub = PublicKey::from_sec1_bytes(&server.server_pub).map_err(|_| BleError::BadPublicKey)?;
    let shared = p256::ecdh::diffie_hellman(secret.to_nonzero_scalar(), server_pub.as_affine());

    // PBKDF2 the two randoms (password) over the ECDH secret (salt) — the way
    // round you'd not expect (PROTOCOL.md).
    let mut password = Vec::with_capacity(2 * RANDOM_BYTES);
    password.extend_from_slice(&server.random1);
    password.extend_from_slice(random2);
    let mut okm = [0u8; 32];
    pbkdf2::pbkdf2_hmac::<Sha256>(&password, shared.raw_secret_bytes().as_slice(), PBKDF2_ITERATIONS, &mut okm);

    let client_pub = secret.public_key().as_affine().to_uncompressed_point();
    let mut auth = tlv(TLV_RANDOM2, random2);
    auth.extend_from_slice(&tlv(TLV_CLIENT_PUBLIC_KEY, client_pub.as_slice()));

    Ok((
        frame(&auth),
        Session {
            key: okm[..16].try_into().unwrap(),
            iv: okm[16..].try_into().unwrap(),
        },
    ))
}

fn aes_cfb_encrypt(session: &Session, mut data: Vec<u8>) -> Vec<u8> {
    cfb_mode::Encryptor::<Aes128>::new(&session.key.into(), &session.iv.into()).encrypt(&mut data);
    data
}

fn aes_cfb_decrypt(session: &Session, mut data: Vec<u8>) -> Vec<u8> {
    cfb_mode::Decryptor::<Aes128>::new(&session.key.into(), &session.iv.into()).decrypt(&mut data);
    data
}

#[derive(Serialize)]
struct WifiData<'a> {
    s: &'a str,
    p: &'a str,
    c: &'a str,
}

#[derive(Serialize)]
struct WifiCmd<'a> {
    cmd: u8,
    id: u32,
    data: WifiData<'a>,
}

/// The encrypted Wi-Fi command to write after the client auth. `cmd` is
/// usually [`cmd::WIFI_TEST_AND_SET`]; `country` is the Wi-Fi regulatory
/// code (the camera may reject an empty one).
pub fn wifi_command(session: &Session, cmd: u8, id: u32, ssid: &str, password: &str, country: &str) -> Result<Vec<u8>, BleError> {
    if ssid.len() > 127 || password.len() > 127 || country.len() > 31 {
        return Err(BleError::TooLong);
    }
    let json = serde_json::to_vec(&WifiCmd {
        cmd,
        id,
        data: WifiData {
            s: ssid,
            p: password,
            c: country,
        },
    })
    .map_err(|_| BleError::BadReply)?;
    Ok(frame(&seal_config(session, &json)))
}

/// What the camera's encrypted reply said. Don't rely on getting one: a
/// camera that joins may tear down BLE before it answers (PROTOCOL.md).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub code: i64,
    pub result: i64,
}

impl Reply {
    /// The camera took the config (and, for test-and-set, joined).
    pub fn ok(&self) -> bool {
        self.code == 0 && self.result == 0
    }
}

/// Decrypt and parse a reassembled reply payload (the ciphertext the
/// transport unframed), reading `data.code`/`result` out of its
/// `TLV(100001, json)` — the mirror of [`wifi_command`].
pub fn parse_reply(session: &Session, payload: &[u8]) -> Result<Reply, BleError> {
    let plain = aes_cfb_decrypt(session, payload.to_vec());
    let json = parse_tlvs(&plain)
        .into_iter()
        .find(|(t, _)| *t == TLV_CONFIG_WIFI)
        .map(|(_, v)| v.to_vec())
        .ok_or(BleError::BadReply)?;
    let v: serde_json::Value = serde_json::from_slice(&json).map_err(|_| BleError::BadReply)?;
    let data = &v["data"];
    Ok(Reply {
        code: data["code"].as_i64().ok_or(BleError::BadReply)?,
        result: data["result"].as_i64().ok_or(BleError::BadReply)?,
    })
}

/// Everything to send after the camera's hello: a fresh ephemeral key and
/// random, the client auth, and the encrypted Wi-Fi command. The app writes
/// `client_auth` then `wifi_command`.
pub fn provision(server: &ServerHello, id: u32, ssid: &str, password: &str, country: &str) -> Result<Provisioning, BleError> {
    let mut rng = rand::rng();
    let mut random2 = [0u8; RANDOM_BYTES];
    rng.fill_bytes(&mut random2);
    // A random 32-byte scalar is a valid secp256r1 key except with
    // negligible probability; retry on the rare miss.
    let (client_auth, session) = loop {
        let mut scalar = [0u8; 32];
        rng.fill_bytes(&mut scalar); // rand::Rng::fill_bytes
        match handshake(server, &scalar, &random2) {
            Ok(pair) => break pair,
            Err(BleError::KeyDerivation) => continue,
            Err(e) => return Err(e),
        }
    };
    let wifi_command = wifi_command(&session, cmd::WIFI_TEST_AND_SET, id, ssid, password, country)?;
    Ok(Provisioning {
        client_auth,
        wifi_command,
        session,
    })
}

/// Reassembles the `[len][payload]` messages the camera sends across several
/// BLE notifications.
#[derive(Default)]
pub struct Reassembler {
    buf: Vec<u8>,
}

impl Reassembler {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a notification's bytes; returns a complete payload once one is in.
    pub fn push(&mut self, chunk: &[u8]) -> Option<Vec<u8>> {
        self.buf.extend_from_slice(chunk);
        if self.buf.len() < 4 {
            return None;
        }
        let len = u32::from_le_bytes(self.buf[..4].try_into().unwrap()) as usize;
        if self.buf.len() < 4 + len {
            return None;
        }
        let payload = self.buf[4..4 + len].to_vec();
        self.buf.drain(..4 + len);
        Some(payload)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // From cmolson/reolink-provisioning TESTVECTORS.md (MIT).
    fn h(s: &str) -> Vec<u8> {
        hex::decode(s).unwrap()
    }

    const CLIENT_PRIV: &str = "1111111111111111111111111111111111111111111111111111111111111111";
    const RANDOM1: &str = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f\
                           202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f";
    const RANDOM2: &str = "fffefdfcfbfaf9f8f7f6f5f4f3f2f1f0efeeedecebeae9e8e7e6e5e4e3e2e1e0\
                           dfdedddcdbdad9d8d7d6d5d4d3d2d1d0cfcecdcccbcac9c8c7c6c5c4c3c2c1c0";
    const CAMERA_PUB: &str = "04d65a93977caa3d1b081852ff57a79e465f1660577304baead505dd3a48589cf\
                              350185e895372df6221ea3a137557e473fddb6755f05bd507c3c533fce9c91285";

    fn server() -> ServerHello {
        ServerHello {
            random1: h(RANDOM1).try_into().unwrap(),
            server_pub: h(CAMERA_PUB).try_into().unwrap(),
        }
    }

    fn fixed_session() -> (Vec<u8>, Session) {
        handshake(&server(), &h(CLIENT_PRIV).try_into().unwrap(), &h(RANDOM2).try_into().unwrap()).unwrap()
    }

    #[test]
    fn key_and_iv_match_the_vectors() {
        let (_, s) = fixed_session();
        assert_eq!(hex::encode(s.key), "68e554ef38cfc21accf5bf4e1a9dbd9b");
        assert_eq!(hex::encode(s.iv), "d68cf656689b3ea2845d003ed2da9a97");
    }

    #[test]
    fn the_client_auth_carries_our_public_key() {
        let (auth, _) = fixed_session();
        // framed TLV(4, random2[64]) || TLV(5, clientPub[65]); the vector's
        // client public key is 04 02 17 e6...
        assert!(hex::encode(&auth).contains("040217e617f0b6443928278f96999e69a2"));
        assert!(auth.windows(64).any(|w| w == h(RANDOM2).as_slice()));
    }

    #[test]
    fn the_wifi_command_matches_the_vector_bytes() {
        let (_, s) = fixed_session();
        let out = wifi_command(&s, cmd::WIFI_TEST_AND_SET, 1, "TestNetwork", "hunter2", "CA").unwrap();
        assert_eq!(
            hex::encode(&out),
            "4a0000000ab7d1ff30f3f366f1d73f7e39f91199078512512efea5a1b6e71e9d\
             5381ff851f20f2ba243cbb0231817093aae4fbd8645b23e83ea52aaf282b1ea8\
             d423d5839b334c43f0929c58a919"
        );
        // 4a000000 = little-endian 74 (8-byte TLV header + 66-byte JSON).
        assert_eq!(&out[..4], &[0x4a, 0, 0, 0]);
    }

    #[test]
    fn a_reply_round_trips() {
        let (_, s) = fixed_session();
        // The camera encrypts TLV(100001, json) the same way we do, so a
        // round trip through our own encrypt proves the parse.
        let json = br#"{"data":{"code":0,"result":0},"id":1,"rep":4}"#;
        let ct = aes_cfb_encrypt(&s, tlv(TLV_CONFIG_WIFI, json));
        let reply = parse_reply(&s, &ct).unwrap();
        assert_eq!(reply, Reply { code: 0, result: 0 });
        assert!(reply.ok());
    }

    #[test]
    fn a_session_survives_the_trip_to_the_app() {
        let (_, s) = fixed_session();
        let back = Session::from_bytes(&s.to_bytes()).unwrap();
        assert_eq!(hex::encode(back.key), "68e554ef38cfc21accf5bf4e1a9dbd9b");
        assert_eq!(hex::encode(back.iv), "d68cf656689b3ea2845d003ed2da9a97");
        assert!(Session::from_bytes(&[0u8; 31]).is_err());
    }

    #[test]
    fn a_refusal_reads_as_not_ok() {
        let (_, s) = fixed_session();
        let ct = seal_config(&s, br#"{"data":{"code":0,"result":-2},"id":1,"rep":4}"#);
        let reply = parse_reply(&s, &ct).unwrap();
        assert!(!reply.ok());
        assert_eq!(reply.result, -2);
        // Garbage (another session's bytes) is a bad reply, not a panic.
        assert_eq!(parse_reply(&s, &[1, 2, 3]), Err(BleError::BadReply));
    }
    #[test]
    fn advertised_name_from_the_uid_vector() {
        assert_eq!(advertised_name("9527000NBAKA1H1U"), "Reolink_t1olgEqnUTlNCi6c");
    }

    #[test]
    fn hello_is_the_version_and_mtu() {
        // frame( TLV(1, le32(1)) || TLV(6, le32(512)) ):
        //   len=0x18 | type1 len4 val1 | type6 len4 val512(0x0200)
        assert_eq!(
            hex::encode(client_hello(512)),
            "18000000010000000400000001000000060000000400000000020000"
        );
    }

    #[test]
    fn the_reassembler_joins_notifications() {
        let msg = frame(b"hello there");
        let (a, b) = msg.split_at(5);
        let mut r = Reassembler::new();
        assert_eq!(r.push(a), None);
        assert_eq!(r.push(b).as_deref(), Some(&b"hello there"[..]));
    }

    #[test]
    fn provision_generates_a_fresh_session_each_time() {
        let a = provision(&server(), 1, "Net", "pw", "US").unwrap();
        let b = provision(&server(), 1, "Net", "pw", "US").unwrap();
        // Random ephemerals, so the client auth and ciphertext differ.
        assert_ne!(a.client_auth, b.client_auth);
        assert_ne!(a.wifi_command, b.wifi_command);
        // A round trip through its own session proves the command decodes.
        let plain = aes_cfb_decrypt(&a.session, a.wifi_command[4..].to_vec());
        let json = super::parse_tlvs(&plain)
            .into_iter()
            .find(|(t, _)| *t == TLV_CONFIG_WIFI)
            .map(|(_, v)| v.to_vec())
            .unwrap();
        let v: serde_json::Value = serde_json::from_slice(&json).unwrap();
        assert_eq!(v["data"]["s"], "Net");
    }
}
