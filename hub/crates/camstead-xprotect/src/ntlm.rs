//! NTLMv2 for a Windows user's token (MS-NLMP, Microsoft's open
//! specification; written from it, its §4.2.4 vectors in the tests).
//! XProtect's identity provider takes a Windows user only through IIS's
//! Windows authentication (`grant_type=windows_credentials`), and the API
//! Gateway doesn't pass NTLM through, so the hub asks the identity
//! provider itself: `NEGOTIATE`, the server's `CHALLENGE`, then an
//! `AUTHENTICATE` with the NTLMv2 response and a MIC, on one connection.
//!
//! Nothing here is ever logged: the messages carry the user's name and a
//! response derived from the password.

use hmac::{Hmac, KeyInit, Mac};
use md4::{Digest, Md4};
use md5::Md5;

const SIGNATURE: &[u8; 8] = b"NTLMSSP\0";

pub mod flags {
    pub const UNICODE: u32 = 0x0000_0001;
    pub const REQUEST_TARGET: u32 = 0x0000_0004;
    pub const NTLM: u32 = 0x0000_0200;
    pub const ALWAYS_SIGN: u32 = 0x0000_8000;
    pub const EXTENDED_SESSIONSECURITY: u32 = 0x0008_0000;
    pub const TARGET_INFO: u32 = 0x0080_0000;
    pub const VERSION: u32 = 0x0200_0000;
    pub const N128: u32 = 0x2000_0000;
    pub const N56: u32 = 0x8000_0000;
}

/// What the hub asks for: Unicode, NTLM with extended session security,
/// the target's information (NTLMv2 needs it), no signing or sealing (the
/// connection is TLS, or the home network).
pub const NEGOTIATE_FLAGS: u32 = flags::UNICODE
    | flags::REQUEST_TARGET
    | flags::NTLM
    | flags::ALWAYS_SIGN
    | flags::EXTENDED_SESSIONSECURITY
    | flags::TARGET_INFO
    | flags::VERSION
    | flags::N128
    | flags::N56;

/// AV pair ids (MS-NLMP §2.2.2.1).
pub mod av {
    pub const EOL: u16 = 0;
    pub const NB_COMPUTER: u16 = 1;
    pub const NB_DOMAIN: u16 = 2;
    pub const FLAGS: u16 = 6;
    pub const TIMESTAMP: u16 = 7;
    pub const TARGET_NAME: u16 = 9;
    pub const CHANNEL_BINDINGS: u16 = 10;
}

/// Windows 10's version field, as clients send it (informational only).
const VERSION: [u8; 8] = [10, 0, 0x61, 0x4a, 0, 0, 0, 15];

fn hmac_md5(key: &[u8], parts: &[&[u8]]) -> [u8; 16] {
    let mut mac = Hmac::<Md5>::new_from_slice(key).expect("any key length");
    for p in parts {
        mac.update(p);
    }
    mac.finalize().into_bytes().into()
}

fn utf16le(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

/// A `DOMAIN\user` login split as Windows does (`.\user` and a bare name
/// have no domain: the server's own accounts).
pub fn split_user(login: &str) -> (String, String) {
    match login.split_once('\\') {
        Some((d, u)) if d != "." => (d.to_string(), u.to_string()),
        Some((_, u)) => (String::new(), u.to_string()),
        None => (String::new(), login.to_string()),
    }
}

/// NTOWFv2: HMAC-MD5 of the NT hash over the upper-cased user and the
/// domain (§3.3.2).
pub fn ntowf_v2(password: &str, user: &str, domain: &str) -> [u8; 16] {
    let nt_hash: [u8; 16] = Md4::digest(utf16le(password)).into();
    hmac_md5(&nt_hash, &[&utf16le(&user.to_uppercase()), &utf16le(domain)])
}

/// The NEGOTIATE message (type 1), with no domain or workstation.
pub fn negotiate() -> Vec<u8> {
    let mut m = Vec::with_capacity(40);
    m.extend_from_slice(SIGNATURE);
    m.extend_from_slice(&1u32.to_le_bytes());
    m.extend_from_slice(&NEGOTIATE_FLAGS.to_le_bytes());
    // Domain and workstation: empty, their offsets past the header.
    for _ in 0..2 {
        m.extend_from_slice(&0u16.to_le_bytes());
        m.extend_from_slice(&0u16.to_le_bytes());
        m.extend_from_slice(&40u32.to_le_bytes());
    }
    m.extend_from_slice(&VERSION);
    m
}

/// The server's CHALLENGE message (type 2), as the hub uses it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Challenge {
    pub flags: u32,
    pub server_challenge: [u8; 8],
    /// The AV pairs, raw (MsvAvEOL included).
    pub target_info: Vec<u8>,
}

fn field(m: &[u8], at: usize) -> Option<&[u8]> {
    let len = usize::from(u16::from_le_bytes(m.get(at..at + 2)?.try_into().ok()?));
    let off = usize::try_from(u32::from_le_bytes(m.get(at + 4..at + 8)?.try_into().ok()?)).ok()?;
    m.get(off..off.checked_add(len)?)
}

impl Challenge {
    pub fn parse(m: &[u8]) -> Option<Self> {
        if m.get(..8)? != SIGNATURE || u32::from_le_bytes(m.get(8..12)?.try_into().ok()?) != 2 {
            return None;
        }
        let flags = u32::from_le_bytes(m.get(20..24)?.try_into().ok()?);
        let server_challenge = m.get(24..32)?.try_into().ok()?;
        let target_info = if m.len() >= 48 { field(m, 40)?.to_vec() } else { Vec::new() };
        Some(Self {
            flags,
            server_challenge,
            target_info,
        })
    }

    /// A challenge message (the fakes' side).
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut m = Vec::new();
        m.extend_from_slice(SIGNATURE);
        m.extend_from_slice(&2u32.to_le_bytes());
        // Target name: empty.
        m.extend_from_slice(&[0, 0, 0, 0]);
        m.extend_from_slice(&56u32.to_le_bytes());
        m.extend_from_slice(&self.flags.to_le_bytes());
        m.extend_from_slice(&self.server_challenge);
        m.extend_from_slice(&[0; 8]);
        let len = u16::try_from(self.target_info.len()).unwrap_or(u16::MAX);
        m.extend_from_slice(&len.to_le_bytes());
        m.extend_from_slice(&len.to_le_bytes());
        m.extend_from_slice(&56u32.to_le_bytes());
        m.extend_from_slice(&VERSION);
        m.extend_from_slice(&self.target_info);
        m
    }

    /// An AV pair's value.
    pub fn av(&self, id: u16) -> Option<&[u8]> {
        pairs(&self.target_info).into_iter().find(|(i, _)| *i == id).map(|(_, v)| v)
    }
}

/// The AV pairs of a target info, up to MsvAvEOL.
pub fn pairs(info: &[u8]) -> Vec<(u16, &[u8])> {
    let mut out = Vec::new();
    let mut at = 0usize;
    while let Some(h) = info.get(at..at + 4) {
        let id = u16::from_le_bytes([h[0], h[1]]);
        let len = usize::from(u16::from_le_bytes([h[2], h[3]]));
        if id == av::EOL {
            break;
        }
        let Some(v) = info.get(at + 4..at + 4 + len) else { break };
        out.push((id, v));
        at += 4 + len;
    }
    out
}

/// Target info as AV pairs, ended with MsvAvEOL.
pub fn target_info(pairs: &[(u16, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    for (id, v) in pairs {
        out.extend_from_slice(&id.to_le_bytes());
        out.extend_from_slice(&u16::try_from(v.len()).unwrap_or(u16::MAX).to_le_bytes());
        out.extend_from_slice(v);
    }
    out.extend_from_slice(&[0, 0, 0, 0]);
    out
}

/// The NTLMv2 `temp` (§3.3.2): version 1.1, the time, the client's
/// challenge and the target info.
pub fn temp(time: u64, client_challenge: &[u8; 8], target_info: &[u8]) -> Vec<u8> {
    let mut t = vec![1, 1, 0, 0, 0, 0, 0, 0];
    t.extend_from_slice(&time.to_le_bytes());
    t.extend_from_slice(client_challenge);
    t.extend_from_slice(&[0; 4]);
    t.extend_from_slice(target_info);
    t.extend_from_slice(&[0; 4]);
    t
}

/// NTProofStr and the session base key for `temp`.
pub fn proof(response_key: &[u8; 16], server_challenge: &[u8; 8], temp: &[u8]) -> ([u8; 16], [u8; 16]) {
    let nt_proof = hmac_md5(response_key, &[server_challenge, temp]);
    let session_key = hmac_md5(response_key, &[&nt_proof]);
    (nt_proof, session_key)
}

/// The channel bindings' hash for TLS (RFC 5929's `tls-server-end-point`
/// in a GSS channel bindings structure with no addresses), for servers
/// with Extended Protection: `cert_hash` is the server certificate's
/// SHA-256.
pub fn channel_bindings(cert_hash: &[u8]) -> [u8; 16] {
    let mut app = b"tls-server-end-point:".to_vec();
    app.extend_from_slice(cert_hash);
    let mut s = vec![0u8; 16];
    s.extend_from_slice(&u32::try_from(app.len()).unwrap_or(u32::MAX).to_le_bytes());
    s.extend_from_slice(&app);
    md5::Md5::digest(&s).into()
}

/// What the AUTHENTICATE message is made from.
pub struct Login<'a> {
    pub user: &'a str,
    pub domain: &'a str,
    pub password: &'a str,
    /// Where the hub is, for the server's log (not checked).
    pub workstation: &'a str,
    /// `HTTP/<server>`, the service the hub means.
    pub target: &'a str,
    /// The server certificate's SHA-256, for channel bindings (none on
    /// plain HTTP).
    pub cert_hash: Option<&'a [u8]>,
}

/// The AUTHENTICATE message (type 3) answering `challenge`: NTLMv2 with
/// the server's timestamp (else `now`, 100 ns since 1601), MsvAvFlags'
/// MIC bit, the target name and channel bindings in the client's target
/// info, and the MIC over the three messages.
pub fn authenticate(
    login: &Login,
    negotiate: &[u8],
    challenge_msg: &[u8],
    challenge: &Challenge,
    client_challenge: [u8; 8],
    now: u64,
) -> Vec<u8> {
    let key = ntowf_v2(login.password, login.user, login.domain);
    let time = challenge
        .av(av::TIMESTAMP)
        .and_then(|t| t.try_into().ok())
        .map_or(now, u64::from_le_bytes);
    let mut info: Vec<(u16, Vec<u8>)> = pairs(&challenge.target_info)
        .into_iter()
        .filter(|(id, _)| ![av::FLAGS, av::TARGET_NAME, av::CHANNEL_BINDINGS].contains(id))
        .map(|(id, v)| (id, v.to_vec()))
        .collect();
    let had_flags = challenge
        .av(av::FLAGS)
        .and_then(|f| f.try_into().ok())
        .map_or(0, u32::from_le_bytes);
    info.push((av::FLAGS, (had_flags | 0x2).to_le_bytes().to_vec()));
    info.push((av::CHANNEL_BINDINGS, login.cert_hash.map_or([0u8; 16], channel_bindings).to_vec()));
    info.push((av::TARGET_NAME, utf16le(login.target)));
    let temp = temp(time, &client_challenge, &target_info(&info));
    let (nt_proof, session_key) = proof(&key, &challenge.server_challenge, &temp);
    let mut nt = nt_proof.to_vec();
    nt.extend_from_slice(&temp);
    // With the server's timestamp, the LMv2 response is zeros (§3.3.2).
    let lm = [0u8; 24];
    let flags = challenge.flags & NEGOTIATE_FLAGS;
    let payload: [&[u8]; 5] = [&lm, &nt, &utf16le(login.domain), &utf16le(login.user), &utf16le(login.workstation)];
    let mut m = Vec::new();
    m.extend_from_slice(SIGNATURE);
    m.extend_from_slice(&3u32.to_le_bytes());
    let mut off = 88u32;
    let mut fields = Vec::new();
    for p in payload {
        let len = u16::try_from(p.len()).unwrap_or(u16::MAX);
        fields.push((len, off));
        off = off.saturating_add(u32::from(len));
    }
    for (len, at) in &fields {
        m.extend_from_slice(&len.to_le_bytes());
        m.extend_from_slice(&len.to_le_bytes());
        m.extend_from_slice(&at.to_le_bytes());
    }
    // No session key exchange: an empty EncryptedRandomSessionKey.
    m.extend_from_slice(&[0, 0, 0, 0]);
    m.extend_from_slice(&off.to_le_bytes());
    m.extend_from_slice(&flags.to_le_bytes());
    m.extend_from_slice(&VERSION);
    let mic_at = m.len();
    m.extend_from_slice(&[0; 16]);
    for p in payload {
        m.extend_from_slice(p);
    }
    // Without key exchange the exported session key is the base key.
    let mic = hmac_md5(&session_key, &[negotiate, challenge_msg, &m]);
    m[mic_at..mic_at + 16].copy_from_slice(&mic);
    m
}

/// The parts of an AUTHENTICATE message a server checks (the fakes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Authenticate {
    pub user: String,
    pub domain: String,
    pub nt_response: Vec<u8>,
    pub mic: [u8; 16],
    /// The message with its MIC zeroed, as the MIC was computed over it.
    pub zeroed: Vec<u8>,
}

fn utf16_string(b: &[u8]) -> Option<String> {
    let units: Vec<u16> = b.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
    String::from_utf16(&units).ok()
}

impl Authenticate {
    pub fn parse(m: &[u8]) -> Option<Self> {
        if m.get(..8)? != SIGNATURE || u32::from_le_bytes(m.get(8..12)?.try_into().ok()?) != 3 || m.len() < 88 {
            return None;
        }
        let nt_response = field(m, 20)?.to_vec();
        let domain = utf16_string(field(m, 28)?)?;
        let user = utf16_string(field(m, 36)?)?;
        let mic: [u8; 16] = m.get(72..88)?.try_into().ok()?;
        let mut zeroed = m.to_vec();
        zeroed[72..88].fill(0);
        Some(Self {
            user,
            domain,
            nt_response,
            mic,
            zeroed,
        })
    }

    /// Whether this answers `server_challenge` with `password`, MIC
    /// included (what a domain controller checks, the fakes' side).
    pub fn verify(&self, password: &str, server_challenge: &[u8; 8], negotiate: &[u8], challenge_msg: &[u8]) -> bool {
        if self.nt_response.len() < 16 + 28 {
            return false;
        }
        let key = ntowf_v2(password, &self.user, &self.domain);
        let (proof_got, temp) = self.nt_response.split_at(16);
        let (nt_proof, session_key) = proof(&key, server_challenge, temp);
        nt_proof == proof_got && hmac_md5(&session_key, &[negotiate, challenge_msg, &self.zeroed]) == self.mic
    }
}

/// Now as Windows counts time: 100 ns since 1601-01-01.
pub fn filetime(unix_ms: i64) -> u64 {
    let ms = u64::try_from(unix_ms).unwrap_or(0);
    (ms + 11_644_473_600_000) * 10_000
}

#[cfg(test)]
mod tests {
    use super::*;

    // MS-NLMP §4.2.4: User, Domain, Password; the server's challenge
    // 0123456789abcdef, the client's aa×8, time 0, AV pairs Domain and
    // Server.
    const SERVER_CHALLENGE: [u8; 8] = [0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef];
    const CLIENT_CHALLENGE: [u8; 8] = [0xaa; 8];

    fn spec_info() -> Vec<u8> {
        target_info(&[(av::NB_DOMAIN, utf16le("Domain")), (av::NB_COMPUTER, utf16le("Server"))])
    }

    #[test]
    fn the_specs_ntlmv2_vectors() {
        let key = ntowf_v2("Password", "User", "Domain");
        assert_eq!(hex::encode(key), "0c868a403bfd7a93a3001ef22ef02e3f");
        let t = temp(0, &CLIENT_CHALLENGE, &spec_info());
        assert_eq!(
            hex::encode(&t),
            concat!(
                "01010000000000000000000000000000aaaaaaaaaaaaaaaa00000000",
                "02000c0044006f006d00610069006e0001000c0053006500720076006500720000000000",
                "00000000"
            )
        );
        let (nt_proof, session_key) = proof(&key, &SERVER_CHALLENGE, &t);
        assert_eq!(hex::encode(nt_proof), "68cd0ab851e51c96aabc927bebef6a1c");
        assert_eq!(hex::encode(session_key), "8de40ccadbc14a82f15cb0ad0de95ca3");
    }

    #[test]
    fn a_login_round_trip_with_its_mic() {
        let challenge = Challenge {
            flags: NEGOTIATE_FLAGS,
            server_challenge: SERVER_CHALLENGE,
            target_info: target_info(&[
                (av::NB_DOMAIN, utf16le("CORP")),
                (av::NB_COMPUTER, utf16le("VMS")),
                (av::TIMESTAMP, 133_000_000_000_000_000u64.to_le_bytes().to_vec()),
            ]),
        };
        let challenge_msg = challenge.to_bytes();
        assert_eq!(Challenge::parse(&challenge_msg), Some(challenge.clone()));
        let neg = negotiate();
        let (domain, user) = split_user(r"CORP\viewer");
        let login = Login {
            user: &user,
            domain: &domain,
            password: "s3cret-Pass",
            workstation: "CAMSTEAD",
            target: "HTTP/vms.corp.example",
            cert_hash: Some(&[7u8; 32]),
        };
        let m = authenticate(&login, &neg, &challenge_msg, &challenge, CLIENT_CHALLENGE, 1);
        let a = Authenticate::parse(&m).unwrap();
        assert_eq!((a.user.as_str(), a.domain.as_str()), ("viewer", "CORP"));
        assert!(a.verify("s3cret-Pass", &SERVER_CHALLENGE, &neg, &challenge_msg));
        assert!(!a.verify("wrong", &SERVER_CHALLENGE, &neg, &challenge_msg));
        assert!(!a.verify("s3cret-Pass", &[0; 8], &neg, &challenge_msg));
        // The server's timestamp is the response's, not the hub's clock.
        assert_eq!(&a.nt_response[24..32], &133_000_000_000_000_000u64.to_le_bytes());
        let tampered = {
            let mut t = m.clone();
            let last = t.len() - 1;
            t[last] ^= 1;
            Authenticate::parse(&t).unwrap()
        };
        assert!(!tampered.verify("s3cret-Pass", &SERVER_CHALLENGE, &neg, &challenge_msg));
    }

    #[test]
    fn windows_logins() {
        assert_eq!(split_user(r"CORP\anna"), ("CORP".into(), "anna".into()));
        assert_eq!(split_user(r".\anna"), (String::new(), "anna".into()));
        assert_eq!(split_user("anna"), (String::new(), "anna".into()));
        assert_eq!(filetime(0), 116_444_736_000_000_000);
    }
}
