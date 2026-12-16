//! STUN messages (RFC 8489) as a WebRTC client and a TURN client (RFC
//! 8656) need them: a binding request for the hub's public address, and
//! TURN's Allocate, Refresh, CreatePermission, Send and Data, with the
//! long-term credential's MESSAGE-INTEGRITY. Written from the RFCs.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use hmac::{Hmac, KeyInit, Mac};
use sha1::Sha1;

pub const MAGIC: u32 = 0x2112_A442;

pub const BINDING: u16 = 0x0001;
pub const ALLOCATE: u16 = 0x0003;
pub const REFRESH: u16 = 0x0004;
pub const SEND: u16 = 0x0006;
pub const DATA: u16 = 0x0007;
pub const CREATE_PERMISSION: u16 = 0x0008;

/// The class bits of a message type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    Request,
    Indication,
    Success,
    Error,
}

pub fn message_type(method: u16, class: Class) -> u16 {
    let c = match class {
        Class::Request => 0b00,
        Class::Indication => 0b01,
        Class::Success => 0b10,
        Class::Error => 0b11,
    };
    let m = method & 0x0fff;
    (m & 0x000f) | ((m & 0x0070) << 1) | ((m & 0x0f80) << 2) | ((c & 1) << 4) | ((c & 2) << 7)
}

pub fn split_type(t: u16) -> (u16, Class) {
    let method = (t & 0x000f) | ((t >> 1) & 0x0070) | ((t >> 2) & 0x0f80);
    let class = match ((t >> 4) & 1) | ((t >> 7) & 2) {
        0 => Class::Request,
        1 => Class::Indication,
        2 => Class::Success,
        _ => Class::Error,
    };
    (method, class)
}

pub mod attr {
    pub const MAPPED_ADDRESS: u16 = 0x0001;
    pub const USERNAME: u16 = 0x0006;
    pub const MESSAGE_INTEGRITY: u16 = 0x0008;
    pub const ERROR_CODE: u16 = 0x0009;
    pub const LIFETIME: u16 = 0x000d;
    pub const XOR_PEER_ADDRESS: u16 = 0x0012;
    pub const DATA: u16 = 0x0013;
    pub const REALM: u16 = 0x0014;
    pub const NONCE: u16 = 0x0015;
    pub const XOR_RELAYED_ADDRESS: u16 = 0x0016;
    pub const REQUESTED_TRANSPORT: u16 = 0x0019;
    pub const XOR_MAPPED_ADDRESS: u16 = 0x0020;
    pub const SOFTWARE: u16 = 0x8022;
}

/// Whether `b` looks like a STUN message (the first two bits zero and the
/// magic cookie in place).
pub fn is_stun(b: &[u8]) -> bool {
    b.len() >= 20 && b[0] & 0xc0 == 0 && u32::from_be_bytes([b[4], b[5], b[6], b[7]]) == MAGIC
}

/// A STUN message being written.
#[derive(Debug, Clone)]
pub struct Message {
    pub kind: u16,
    pub id: [u8; 12],
    pub attrs: Vec<(u16, Vec<u8>)>,
}

impl Message {
    pub fn new(method: u16, class: Class, id: [u8; 12]) -> Self {
        Self {
            kind: message_type(method, class),
            id,
            attrs: Vec::new(),
        }
    }

    pub fn with(mut self, attr: u16, value: Vec<u8>) -> Self {
        self.attrs.push((attr, value));
        self
    }

    fn body(&self) -> Vec<u8> {
        let mut b = Vec::new();
        for (t, v) in &self.attrs {
            b.extend_from_slice(&t.to_be_bytes());
            b.extend_from_slice(&(v.len() as u16).to_be_bytes());
            b.extend_from_slice(v);
            b.resize(b.len().div_ceil(4) * 4, 0);
        }
        b
    }

    fn header(&self, len: usize) -> Vec<u8> {
        let mut h = Vec::with_capacity(20);
        h.extend_from_slice(&self.kind.to_be_bytes());
        h.extend_from_slice(&(len as u16).to_be_bytes());
        h.extend_from_slice(&MAGIC.to_be_bytes());
        h.extend_from_slice(&self.id);
        h
    }

    /// The message's bytes, without integrity.
    pub fn encode(&self) -> Vec<u8> {
        let body = self.body();
        let mut out = self.header(body.len());
        out.extend(body);
        out
    }

    /// The message's bytes, signed with `key` (MESSAGE-INTEGRITY last).
    pub fn encode_signed(&self, key: &[u8]) -> Vec<u8> {
        let body = self.body();
        // The header's length counts the integrity attribute (4 + 20).
        let mut out = self.header(body.len() + 24);
        out.extend(body);
        let mut mac = Hmac::<Sha1>::new_from_slice(key).expect("any key length");
        mac.update(&out);
        let sum = mac.finalize().into_bytes();
        out.extend_from_slice(&attr::MESSAGE_INTEGRITY.to_be_bytes());
        out.extend_from_slice(&20u16.to_be_bytes());
        out.extend_from_slice(&sum);
        out
    }
}

/// A STUN message read.
#[derive(Debug, Clone)]
pub struct Parsed {
    pub method: u16,
    pub class: Class,
    pub id: [u8; 12],
    pub attrs: Vec<(u16, Vec<u8>)>,
    /// Where MESSAGE-INTEGRITY starts, when there is one.
    integrity_at: Option<usize>,
    raw: Vec<u8>,
}

impl Parsed {
    pub fn parse(b: &[u8]) -> Option<Self> {
        if !is_stun(b) {
            return None;
        }
        let len = usize::from(u16::from_be_bytes([b[2], b[3]]));
        let end = 20usize.checked_add(len)?;
        if b.len() < end || len % 4 != 0 {
            return None;
        }
        let (method, class) = split_type(u16::from_be_bytes([b[0], b[1]]));
        let mut id = [0u8; 12];
        id.copy_from_slice(&b[8..20]);
        let mut attrs = Vec::new();
        let mut at = 20;
        let mut integrity_at = None;
        while at + 4 <= end {
            let t = u16::from_be_bytes([b[at], b[at + 1]]);
            let l = usize::from(u16::from_be_bytes([b[at + 2], b[at + 3]]));
            let v = b.get(at + 4..at + 4 + l)?;
            if t == attr::MESSAGE_INTEGRITY {
                integrity_at = Some(at);
            }
            attrs.push((t, v.to_vec()));
            at += 4 + l.div_ceil(4) * 4;
        }
        Some(Self {
            method,
            class,
            id,
            attrs,
            integrity_at,
            raw: b[..end].to_vec(),
        })
    }

    pub fn get(&self, t: u16) -> Option<&[u8]> {
        self.attrs.iter().find(|(a, _)| *a == t).map(|(_, v)| v.as_slice())
    }

    pub fn text(&self, t: u16) -> Option<String> {
        self.get(t).map(|v| String::from_utf8_lossy(v).into_owned())
    }

    pub fn address(&self, t: u16) -> Option<SocketAddr> {
        xor_address(self.get(t)?, &self.id)
    }

    /// The error code (`ERROR-CODE`: class × 100 + number).
    pub fn error(&self) -> Option<u16> {
        let v = self.get(attr::ERROR_CODE)?;
        (v.len() >= 4).then(|| u16::from(v[2] & 7) * 100 + u16::from(v[3]))
    }

    /// Whether its MESSAGE-INTEGRITY checks out with `key`.
    pub fn verify(&self, key: &[u8]) -> bool {
        let Some(at) = self.integrity_at else { return false };
        let Some(sum) = self.get(attr::MESSAGE_INTEGRITY) else {
            return false;
        };
        let mut signed = self.raw[..at].to_vec();
        let len = (at - 20 + 24) as u16;
        signed[2..4].copy_from_slice(&len.to_be_bytes());
        let mut mac = Hmac::<Sha1>::new_from_slice(key).expect("any key length");
        mac.update(&signed);
        mac.verify_slice(sum).is_ok()
    }
}

/// An address as the XOR-…-ADDRESS attributes carry it.
pub fn xor_address_value(addr: SocketAddr, id: &[u8; 12]) -> Vec<u8> {
    let port = addr.port() ^ (MAGIC >> 16) as u16;
    let mut v = vec![0];
    match addr.ip() {
        IpAddr::V4(ip) => {
            v.push(1);
            v.extend_from_slice(&port.to_be_bytes());
            v.extend_from_slice(&(u32::from(ip) ^ MAGIC).to_be_bytes());
        }
        IpAddr::V6(ip) => {
            v.push(2);
            v.extend_from_slice(&port.to_be_bytes());
            let mut key = MAGIC.to_be_bytes().to_vec();
            key.extend_from_slice(id);
            v.extend(ip.octets().iter().zip(key).map(|(a, k)| a ^ k));
        }
    }
    v
}

pub fn xor_address(v: &[u8], id: &[u8; 12]) -> Option<SocketAddr> {
    if v.len() < 8 {
        return None;
    }
    let port = u16::from_be_bytes([v[2], v[3]]) ^ (MAGIC >> 16) as u16;
    match v[1] {
        1 => {
            let ip = u32::from_be_bytes([v[4], v[5], v[6], v[7]]) ^ MAGIC;
            Some(SocketAddr::new(IpAddr::V4(Ipv4Addr::from(ip)), port))
        }
        2 if v.len() >= 20 => {
            let mut key = MAGIC.to_be_bytes().to_vec();
            key.extend_from_slice(id);
            let mut o = [0u8; 16];
            for (i, b) in o.iter_mut().enumerate() {
                *b = v[4 + i] ^ key[i];
            }
            Some(SocketAddr::new(IpAddr::V6(Ipv6Addr::from(o)), port))
        }
        _ => None,
    }
}

/// The long-term credential's key: MD5 of `username:realm:password`.
pub fn long_term_key(username: &str, realm: &str, password: &str) -> Vec<u8> {
    use md5::{Digest, Md5};
    Md5::digest(format!("{username}:{realm}:{password}").as_bytes()).to_vec()
}

pub fn new_id() -> [u8; 12] {
    rand::random()
}

/// A binding request (for the hub's public address).
pub fn binding_request(id: [u8; 12]) -> Vec<u8> {
    Message::new(BINDING, Class::Request, id).encode()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_and_addresses_round_trip() {
        assert_eq!(message_type(ALLOCATE, Class::Request), 0x0003);
        assert_eq!(message_type(ALLOCATE, Class::Success), 0x0103);
        assert_eq!(message_type(ALLOCATE, Class::Error), 0x0113);
        assert_eq!(message_type(SEND, Class::Indication), 0x0016);
        assert_eq!(message_type(DATA, Class::Indication), 0x0017);
        assert_eq!(message_type(CREATE_PERMISSION, Class::Success), 0x0108);
        for t in [0x0001u16, 0x0101, 0x0113, 0x0016, 0x0017, 0x0108] {
            let (m, c) = split_type(t);
            assert_eq!(message_type(m, c), t);
        }
        let id = new_id();
        for a in ["192.0.2.10:40000", "[2001:db8::1]:3478"] {
            let addr: SocketAddr = a.parse().unwrap();
            assert_eq!(xor_address(&xor_address_value(addr, &id), &id), Some(addr));
        }
    }

    #[test]
    fn integrity_signs_and_checks() {
        let key = long_term_key("user", "realm", "pass");
        let m = Message::new(ALLOCATE, Class::Request, new_id())
            .with(attr::REQUESTED_TRANSPORT, vec![17, 0, 0, 0])
            .with(attr::USERNAME, b"user".to_vec());
        let bytes = m.encode_signed(&key);
        let p = Parsed::parse(&bytes).unwrap();
        assert_eq!((p.method, p.class), (ALLOCATE, Class::Request));
        assert!(p.verify(&key));
        assert!(!p.verify(&long_term_key("user", "realm", "other")));
        assert_eq!(p.text(attr::USERNAME).as_deref(), Some("user"));
        assert!(!Parsed::parse(&m.encode()).unwrap().verify(&key), "unsigned");
        // RFC 5769's sample long-term key: MD5("user:realm:pass").
        assert_eq!(
            hex::encode(long_term_key("user", "realm", "pass")),
            "8493fbc53ba582fb4c044c456bdc40eb"
        );
    }
}
