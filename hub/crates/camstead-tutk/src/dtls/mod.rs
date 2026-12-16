//! A small DTLS 1.2 (RFC 6347) for the two suites TUTK cameras use, and
//! nothing else (ADR 0082): `TLS_ECDHE_PSK_WITH_CHACHA20_POLY1305_SHA256`
//! (`0xCCAC`, RFC 5489 and RFC 7905), which the hub speaks as the client on
//! a camera's main channel, and `TLS_PSK_WITH_AES_128_CBC_SHA256` (RFC
//! 5487), which the camera speaks as the client on its talk channel, with
//! the hub as the server. Both roles are here; the fakes' cameras use the
//! other side of each.
//!
//! No certificates, no renegotiation, no resumption, no extended master
//! secret (go2rtc turns it off), no other suite. The ClientHello offers
//! what pion/dtls does with go2rtc's configuration (the suite, X25519,
//! P-256 and P-384, uncompressed points, pion's signature algorithms, an
//! empty renegotiation_info), so a camera sees the hello go2rtc's client
//! sends. Checked against pion/dtls v3.0.10 with go2rtc's suite in the QA
//! (`docs/qa/2026-10-23-tutk`).
//!
//! [`Endpoint`] is the state machine: datagrams in, datagrams out, a timer
//! for retransmissions. [`conn`] runs one over any datagram transport (an
//! IOTC channel, or UDP in the QA's interop checks).

pub mod conn;
pub mod crypto;

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use crypto::{CryptoError, Ecdh, Keys};
pub use crypto::{Curve, Suite};

const VERSION: [u8; 2] = [0xfe, 0xfd];
/// HelloVerifyRequest's version (RFC 6347 §4.2.1: DTLS 1.0's).
const HVR_VERSION: [u8; 2] = [0xfe, 0xff];

const CT_CCS: u8 = 20;
const CT_ALERT: u8 = 21;
const CT_HANDSHAKE: u8 = 22;
const CT_APP: u8 = 23;

const HT_CLIENT_HELLO: u8 = 1;
const HT_SERVER_HELLO: u8 = 2;
const HT_HELLO_VERIFY: u8 = 3;
const HT_SERVER_KEY_EXCHANGE: u8 = 12;
const HT_SERVER_HELLO_DONE: u8 = 14;
const HT_CLIENT_KEY_EXCHANGE: u8 = 16;
const HT_FINISHED: u8 = 20;

const EXT_SUPPORTED_GROUPS: u16 = 10;
const EXT_POINT_FORMATS: u16 = 11;
const EXT_SIGNATURE_ALGORITHMS: u16 = 13;
const EXT_RENEGOTIATION_INFO: u16 = 0xff01;
/// pion's default signature algorithms (ECDSA and RSA with SHA-256, 384,
/// 512; Ed25519): offered only so the hello looks like go2rtc's.
const SIGNATURE_ALGORITHMS: [u16; 7] = [0x0403, 0x0503, 0x0603, 0x0401, 0x0501, 0x0601, 0x0807];

const ALERT_FATAL: u8 = 2;
const ALERT_CLOSE_NOTIFY: u8 = 0;
const ALERT_HANDSHAKE_FAILURE: u8 = 40;
const ALERT_DECRYPT_ERROR: u8 = 51;

const RECORD_HEADER: usize = 13;
const HS_HEADER: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Client,
    Server,
}

#[derive(Clone)]
pub struct Config {
    pub role: Role,
    /// The client offers these, in order; the server takes the first of the
    /// client's it has.
    pub suites: Vec<Suite>,
    pub psk: Vec<u8>,
    /// The client's PSK identity; the server's identity hint.
    pub identity: Vec<u8>,
    /// The server answers the first ClientHello with a HelloVerifyRequest.
    pub hello_verify: bool,
    /// The largest datagram sent.
    pub mtu: usize,
    /// The first retransmission's wait (it doubles, to 60 s).
    pub retransmit: Duration,
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The PSK is a key: never printed.
        f.debug_struct("Config")
            .field("role", &self.role)
            .field("suites", &self.suites)
            .finish_non_exhaustive()
    }
}

impl Config {
    /// As go2rtc's configuration: identity `AUTHPWD_admin`, MTU 1200, the
    /// first retransmission after 300 ms; a server sends no
    /// HelloVerifyRequest (go2rtc's back-channel server doesn't).
    pub fn new(role: Role, suite: Suite, psk: Vec<u8>) -> Self {
        Self {
            role,
            suites: vec![suite],
            psk,
            identity: b"AUTHPWD_admin".to_vec(),
            hello_verify: false,
            mtu: 1200,
            retransmit: Duration::from_millis(300),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DtlsError {
    #[error("DTLS: {0}")]
    Protocol(String),
    #[error("DTLS: the peer sent alert {0}")]
    Alert(u8),
    #[error("DTLS: the keys don't match (the PSK differs)")]
    BadFinished,
    #[error("DTLS: {0}")]
    Crypto(#[from] CryptoError),
    #[error("DTLS: the connection is closed")]
    Closed,
    #[error("DTLS: not connected yet")]
    NotConnected,
    #[error("DTLS: a message too long for one datagram")]
    TooLong,
}

fn protocol(m: impl Into<String>) -> DtlsError {
    DtlsError::Protocol(m.into())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// The client sent its hello: a HelloVerifyRequest or the server's
    /// flight next.
    ClientHello,
    /// The client is reading the server's flight (ServerHello …
    /// ServerHelloDone).
    ClientServerFlight,
    /// The client sent its key exchange and Finished: the server's
    /// Finished next.
    ClientFinished,
    /// The server waits for a ClientHello (with the cookie, if asked).
    ServerHello,
    /// The server sent its flight: the client's key exchange and Finished
    /// next.
    ServerClientFlight,
    Connected,
    Closed,
}

/// The highest sequence number seen and the 64 below it (RFC 6347
/// §4.1.2.6).
#[derive(Default, Clone, Copy)]
struct Window {
    top: Option<u64>,
    bits: u64,
}

impl Window {
    fn seen(&self, seq: u64) -> bool {
        match self.top {
            None => false,
            Some(top) if seq > top => false,
            Some(top) => top - seq >= 64 || self.bits & (1 << (top - seq)) != 0,
        }
    }

    fn mark(&mut self, seq: u64) {
        match self.top {
            None => {
                self.top = Some(seq);
                self.bits = 1;
            }
            Some(top) if seq > top => {
                let shift = seq - top;
                self.bits = if shift >= 64 { 0 } else { self.bits << shift };
                self.bits |= 1;
                self.top = Some(seq);
            }
            Some(top) => self.bits |= 1 << (top - seq),
        }
    }
}

/// A handshake message being reassembled from its fragments.
struct Assembly {
    typ: u8,
    body: Vec<u8>,
    have: Vec<bool>,
}

impl Assembly {
    fn complete(&self) -> bool {
        self.have.iter().all(|b| *b)
    }
}

/// One record of a flight, kept to be sent again.
#[derive(Clone)]
struct Out {
    epoch: u16,
    content_type: u8,
    payload: Vec<u8>,
}

/// One side of a DTLS connection, without I/O.
pub struct Endpoint {
    cfg: Config,
    phase: Phase,
    local_random: [u8; 32],
    peer_random: [u8; 32],
    cookie: Vec<u8>,
    suite: Option<Suite>,
    ecdh: Option<Ecdh>,
    peer_renegotiation: bool,
    /// The client's offered groups (the server picks one).
    peer_groups: Vec<Curve>,
    transcript: Vec<u8>,
    /// The first ClientHello, until the server answers it (a
    /// HelloVerifyRequest replaces it in the transcript).
    first_hello: Option<Vec<u8>>,
    master: Option<[u8; 48]>,
    keys: Option<Keys>,
    send_hs: u16,
    recv_hs: u16,
    write_seq: [u64; 2],
    replay: [Window; 2],
    assemblies: HashMap<u16, Assembly>,
    flight: Vec<Out>,
    timer: Option<Instant>,
    rto: Duration,
    out: VecDeque<Vec<u8>>,
    app: VecDeque<Vec<u8>>,
    /// The peer sent an old handshake message again: it lost our flight.
    resend: bool,
}

fn u24(n: usize) -> [u8; 3] {
    let b = (n as u32).to_be_bytes();
    [b[1], b[2], b[3]]
}

fn read_u24(b: &[u8]) -> usize {
    (usize::from(b[0]) << 16) | (usize::from(b[1]) << 8) | usize::from(b[2])
}

fn handshake_message(typ: u8, seq: u16, body: &[u8]) -> Vec<u8> {
    let mut m = Vec::with_capacity(HS_HEADER + body.len());
    m.push(typ);
    m.extend_from_slice(&u24(body.len()));
    m.extend_from_slice(&seq.to_be_bytes());
    m.extend_from_slice(&[0, 0, 0]);
    m.extend_from_slice(&u24(body.len()));
    m.extend_from_slice(body);
    m
}

fn extension(out: &mut Vec<u8>, typ: u16, data: &[u8]) {
    out.extend_from_slice(&typ.to_be_bytes());
    out.extend_from_slice(&(data.len() as u16).to_be_bytes());
    out.extend_from_slice(data);
}

/// A cursor over a message's fields.
struct Reader<'a> {
    b: &'a [u8],
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], DtlsError> {
        if self.b.len() < n {
            return Err(protocol("a message ended early"));
        }
        let (h, t) = self.b.split_at(n);
        self.b = t;
        Ok(h)
    }

    fn u8(&mut self) -> Result<u8, DtlsError> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, DtlsError> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    fn vec8(&mut self) -> Result<&'a [u8], DtlsError> {
        let n = usize::from(self.u8()?);
        self.take(n)
    }

    fn vec16(&mut self) -> Result<&'a [u8], DtlsError> {
        let n = usize::from(self.u16()?);
        self.take(n)
    }

    fn rest(&mut self) -> &'a [u8] {
        std::mem::take(&mut self.b)
    }
}

/// The extensions of a hello: (type, data).
fn extensions(data: &[u8]) -> Result<Vec<(u16, &[u8])>, DtlsError> {
    let mut r = Reader { b: data };
    let mut out = Vec::new();
    while !r.b.is_empty() {
        let t = r.u16()?;
        out.push((t, r.vec16()?));
    }
    Ok(out)
}

impl Endpoint {
    pub fn new(cfg: Config) -> Result<Self, DtlsError> {
        if cfg.suites.is_empty() {
            return Err(protocol("no suite"));
        }
        let role = cfg.role;
        let rto = cfg.retransmit;
        let mut e = Self {
            cfg,
            phase: if role == Role::Client {
                Phase::ClientHello
            } else {
                Phase::ServerHello
            },
            local_random: rand::random(),
            peer_random: [0; 32],
            cookie: Vec::new(),
            suite: None,
            ecdh: None,
            peer_renegotiation: false,
            peer_groups: Vec::new(),
            transcript: Vec::new(),
            first_hello: None,
            master: None,
            keys: None,
            send_hs: 0,
            recv_hs: 0,
            write_seq: [0; 2],
            replay: [Window::default(); 2],
            assemblies: HashMap::new(),
            flight: Vec::new(),
            timer: None,
            rto,
            out: VecDeque::new(),
            app: VecDeque::new(),
            resend: false,
        };
        if role == Role::Server {
            e.cookie = rand::random::<[u8; 20]>().to_vec();
        }
        Ok(e)
    }

    /// Starts the handshake (the client's hello). The server waits.
    pub fn start(&mut self, now: Instant) -> Result<(), DtlsError> {
        if self.cfg.role == Role::Client && self.flight.is_empty() {
            let hello = self.client_hello();
            self.first_hello = Some(hello.clone());
            self.send_flight(
                now,
                vec![Out {
                    epoch: 0,
                    content_type: CT_HANDSHAKE,
                    payload: hello,
                }],
                true,
            )?;
        }
        Ok(())
    }

    pub fn is_connected(&self) -> bool {
        self.phase == Phase::Connected
    }

    pub fn is_closed(&self) -> bool {
        self.phase == Phase::Closed
    }

    pub fn suite(&self) -> Option<Suite> {
        self.suite
    }

    /// The next datagram to send.
    pub fn poll_transmit(&mut self) -> Option<Vec<u8>> {
        self.out.pop_front()
    }

    /// Application data received.
    pub fn poll_app(&mut self) -> Option<Vec<u8>> {
        self.app.pop_front()
    }

    /// When [`Self::handle_timeout`] wants to run.
    pub fn poll_timeout(&self) -> Option<Instant> {
        self.timer
    }

    /// The retransmission timer ran out: the flight goes again.
    pub fn handle_timeout(&mut self, now: Instant) -> Result<(), DtlsError> {
        match self.timer {
            Some(t) if now >= t => {
                self.rto = (self.rto * 2).min(Duration::from_secs(60));
                self.transmit_flight()?;
                self.timer = Some(now + self.rto);
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Application data to the peer, as one record.
    pub fn send(&mut self, data: &[u8]) -> Result<(), DtlsError> {
        match self.phase {
            Phase::Connected => {}
            Phase::Closed => return Err(DtlsError::Closed),
            _ => return Err(DtlsError::NotConnected),
        }
        let record = self.record(1, CT_APP, data)?;
        if record.len() > self.cfg.mtu {
            return Err(DtlsError::TooLong);
        }
        self.out.push_back(record);
        Ok(())
    }

    /// Ends the connection with close_notify.
    pub fn close(&mut self) {
        if self.phase == Phase::Connected
            && let Ok(r) = self.record(1, CT_ALERT, &[1, ALERT_CLOSE_NOTIFY])
        {
            self.out.push_back(r);
        }
        self.phase = Phase::Closed;
        self.timer = None;
    }

    fn alert(&mut self, description: u8) {
        let epoch = if self.keys.is_some() && self.phase == Phase::Connected {
            1
        } else {
            0
        };
        if let Ok(r) = self.record(epoch, CT_ALERT, &[ALERT_FATAL, description]) {
            self.out.push_back(r);
        }
        self.phase = Phase::Closed;
        self.timer = None;
    }

    fn record(&mut self, epoch: u16, content_type: u8, plain: &[u8]) -> Result<Vec<u8>, DtlsError> {
        let e = usize::from(epoch);
        let seq = self.write_seq[e];
        self.write_seq[e] += 1;
        let fragment = if epoch == 0 {
            plain.to_vec()
        } else {
            self.keys
                .as_ref()
                .ok_or_else(|| protocol("no keys yet"))?
                .write
                .seal(epoch, seq, content_type, plain)
        };
        let mut r = Vec::with_capacity(RECORD_HEADER + fragment.len());
        r.push(content_type);
        r.extend_from_slice(&VERSION);
        r.extend_from_slice(&epoch.to_be_bytes());
        r.extend_from_slice(&seq.to_be_bytes()[2..]);
        r.extend_from_slice(&(fragment.len() as u16).to_be_bytes());
        r.extend_from_slice(&fragment);
        Ok(r)
    }

    /// Sends the flight's records, packed into as few datagrams as fit.
    fn transmit_flight(&mut self) -> Result<(), DtlsError> {
        let flight = self.flight.clone();
        let mut datagram = Vec::new();
        for o in &flight {
            let r = self.record(o.epoch, o.content_type, &o.payload)?;
            if !datagram.is_empty() && datagram.len() + r.len() > self.cfg.mtu {
                self.out.push_back(std::mem::take(&mut datagram));
            }
            if r.len() > self.cfg.mtu {
                return Err(DtlsError::TooLong);
            }
            datagram.extend_from_slice(&r);
        }
        if !datagram.is_empty() {
            self.out.push_back(datagram);
        }
        Ok(())
    }

    fn send_flight(&mut self, now: Instant, flight: Vec<Out>, expects_answer: bool) -> Result<(), DtlsError> {
        self.flight = flight;
        self.rto = self.cfg.retransmit;
        self.transmit_flight()?;
        self.timer = expects_answer.then(|| now + self.rto);
        Ok(())
    }

    fn next_message(&mut self, typ: u8, body: &[u8]) -> Vec<u8> {
        let m = handshake_message(typ, self.send_hs, body);
        self.send_hs = self.send_hs.wrapping_add(1);
        m
    }

    fn client_hello(&mut self) -> Vec<u8> {
        let mut b = Vec::with_capacity(160);
        b.extend_from_slice(&VERSION);
        b.extend_from_slice(&self.local_random);
        b.push(0); // no session id
        b.push(self.cookie.len() as u8);
        b.extend_from_slice(&self.cookie);
        b.extend_from_slice(&((self.cfg.suites.len() * 2) as u16).to_be_bytes());
        for s in &self.cfg.suites {
            b.extend_from_slice(&s.id().to_be_bytes());
        }
        b.extend_from_slice(&[1, 0]); // null compression
        let mut ext = Vec::new();
        let mut sigs = ((SIGNATURE_ALGORITHMS.len() * 2) as u16).to_be_bytes().to_vec();
        for s in SIGNATURE_ALGORITHMS {
            sigs.extend_from_slice(&s.to_be_bytes());
        }
        extension(&mut ext, EXT_SIGNATURE_ALGORITHMS, &sigs);
        extension(&mut ext, EXT_RENEGOTIATION_INFO, &[0]);
        if self.cfg.suites.iter().any(|s| s.ecdhe()) {
            let mut groups = ((Curve::OFFERED.len() * 2) as u16).to_be_bytes().to_vec();
            for c in Curve::OFFERED {
                groups.extend_from_slice(&c.id().to_be_bytes());
            }
            extension(&mut ext, EXT_SUPPORTED_GROUPS, &groups);
            extension(&mut ext, EXT_POINT_FORMATS, &[1, 0]);
        }
        b.extend_from_slice(&(ext.len() as u16).to_be_bytes());
        b.extend_from_slice(&ext);
        self.next_message(HT_CLIENT_HELLO, &b)
    }

    /// One datagram from the peer: zero or more records.
    pub fn handle(&mut self, now: Instant, datagram: &[u8]) -> Result<(), DtlsError> {
        if self.phase == Phase::Closed {
            return Err(DtlsError::Closed);
        }
        let mut rest = datagram;
        self.resend = false;
        while rest.len() >= RECORD_HEADER {
            let content_type = rest[0];
            let epoch = u16::from_be_bytes([rest[3], rest[4]]);
            let seq = u64::from_be_bytes([0, 0, rest[5], rest[6], rest[7], rest[8], rest[9], rest[10]]);
            let len = usize::from(u16::from_be_bytes([rest[11], rest[12]]));
            if rest.len() < RECORD_HEADER + len {
                break;
            }
            let fragment = &rest[RECORD_HEADER..RECORD_HEADER + len];
            rest = &rest[RECORD_HEADER + len..];
            if epoch > 1 || self.replay[usize::from(epoch)].seen(seq) {
                continue;
            }
            let plain = if epoch == 0 {
                fragment.to_vec()
            } else {
                // A record that doesn't decrypt is dropped (RFC 6347 §4.1.2.7).
                match self.keys.as_ref().map(|k| k.read.open(epoch, seq, content_type, fragment)) {
                    Some(Ok(p)) => p,
                    _ => continue,
                }
            };
            self.replay[usize::from(epoch)].mark(seq);
            match content_type {
                CT_CCS => {}
                CT_ALERT => {
                    if plain.len() >= 2 {
                        if plain[1] == ALERT_CLOSE_NOTIFY {
                            self.phase = Phase::Closed;
                            self.timer = None;
                            return Err(DtlsError::Closed);
                        }
                        if plain[0] == ALERT_FATAL {
                            self.phase = Phase::Closed;
                            self.timer = None;
                            return Err(DtlsError::Alert(plain[1]));
                        }
                    }
                }
                CT_HANDSHAKE => {
                    if let Err(e) = self.handshake_records(now, &plain) {
                        let d = if e == DtlsError::BadFinished {
                            ALERT_DECRYPT_ERROR
                        } else {
                            ALERT_HANDSHAKE_FAILURE
                        };
                        self.alert(d);
                        return Err(e);
                    }
                }
                CT_APP if epoch == 1 && self.phase == Phase::Connected => self.app.push_back(plain),
                _ => {}
            }
        }
        if self.resend && !self.flight.is_empty() {
            self.transmit_flight()?;
        }
        Ok(())
    }

    fn handshake_records(&mut self, now: Instant, mut data: &[u8]) -> Result<(), DtlsError> {
        while data.len() >= HS_HEADER {
            let typ = data[0];
            let length = read_u24(&data[1..4]);
            let seq = u16::from_be_bytes([data[4], data[5]]);
            let offset = read_u24(&data[6..9]);
            let flen = read_u24(&data[9..12]);
            if data.len() < HS_HEADER + flen || offset + flen > length || length > 1 << 16 {
                return Err(protocol("a handshake fragment didn't add up"));
            }
            let fragment = &data[HS_HEADER..HS_HEADER + flen];
            data = &data[HS_HEADER + flen..];
            // A server may answer the cookie's hello at another sequence
            // number than the one after its HelloVerifyRequest.
            if typ == HT_SERVER_HELLO && self.phase == Phase::ClientHello && seq != self.recv_hs {
                self.recv_hs = seq;
                self.assemblies.clear();
            }
            if seq < self.recv_hs {
                self.resend = true;
                continue;
            }
            if seq > self.recv_hs.wrapping_add(8) {
                continue;
            }
            let a = self.assemblies.entry(seq).or_insert_with(|| Assembly {
                typ,
                body: vec![0; length],
                have: vec![length == 0; length.max(1)],
            });
            if a.typ != typ || a.body.len() != length {
                continue;
            }
            a.body[offset..offset + flen].copy_from_slice(fragment);
            for h in &mut a.have[offset..offset + flen] {
                *h = true;
            }
            while self.assemblies.get(&self.recv_hs).is_some_and(Assembly::complete) {
                let a = self.assemblies.remove(&self.recv_hs).expect("present");
                let seq = self.recv_hs;
                self.recv_hs = self.recv_hs.wrapping_add(1);
                self.message(now, a.typ, seq, &a.body)?;
            }
        }
        Ok(())
    }

    fn message(&mut self, now: Instant, typ: u8, seq: u16, body: &[u8]) -> Result<(), DtlsError> {
        let full = handshake_message(typ, seq, body);
        match (self.cfg.role, typ) {
            (Role::Client, HT_HELLO_VERIFY) if self.phase == Phase::ClientHello => {
                let mut r = Reader { b: body };
                r.take(2)?;
                self.cookie = r.vec8()?.to_vec();
                self.first_hello = None;
                let hello = self.client_hello();
                self.transcript = hello.clone();
                self.send_flight(
                    now,
                    vec![Out {
                        epoch: 0,
                        content_type: CT_HANDSHAKE,
                        payload: hello,
                    }],
                    true,
                )
            }
            (Role::Client, HT_SERVER_HELLO) if self.phase == Phase::ClientHello => {
                if let Some(first) = self.first_hello.take() {
                    self.transcript = first;
                }
                self.server_hello(body)?;
                self.transcript.extend_from_slice(&full);
                self.phase = Phase::ClientServerFlight;
                Ok(())
            }
            (Role::Client, HT_SERVER_KEY_EXCHANGE) if self.phase == Phase::ClientServerFlight => {
                self.server_key_exchange(body)?;
                self.transcript.extend_from_slice(&full);
                Ok(())
            }
            (Role::Client, HT_SERVER_HELLO_DONE) if self.phase == Phase::ClientServerFlight => {
                self.transcript.extend_from_slice(&full);
                self.client_finish(now)
            }
            (Role::Client, HT_FINISHED) if self.phase == Phase::ClientFinished => {
                let want = crypto::verify_data(self.master.as_ref().expect("keys"), "server finished", &self.transcript);
                if body != want {
                    return Err(DtlsError::BadFinished);
                }
                self.transcript.extend_from_slice(&full);
                self.phase = Phase::Connected;
                self.timer = None;
                // The server's Finished answers the client's last flight:
                // nothing is sent again, whatever repeats.
                self.flight.clear();
                Ok(())
            }
            (Role::Server, HT_CLIENT_HELLO) if self.phase == Phase::ServerHello => self.client_hello_in(now, seq, body, &full),
            (Role::Server, HT_CLIENT_KEY_EXCHANGE) if self.phase == Phase::ServerClientFlight => {
                self.client_key_exchange(body)?;
                self.transcript.extend_from_slice(&full);
                Ok(())
            }
            (Role::Server, HT_FINISHED) if self.phase == Phase::ServerClientFlight => {
                let master = self.master.ok_or_else(|| protocol("Finished before the key exchange"))?;
                let want = crypto::verify_data(&master, "client finished", &self.transcript);
                if body != want {
                    return Err(DtlsError::BadFinished);
                }
                self.transcript.extend_from_slice(&full);
                let verify = crypto::verify_data(&master, "server finished", &self.transcript);
                let fin = self.next_message(HT_FINISHED, &verify);
                self.transcript.extend_from_slice(&fin);
                self.phase = Phase::Connected;
                // Kept for a client that lost it: sent again when it repeats.
                self.send_flight(
                    now,
                    vec![
                        Out {
                            epoch: 0,
                            content_type: CT_CCS,
                            payload: vec![1],
                        },
                        Out {
                            epoch: 1,
                            content_type: CT_HANDSHAKE,
                            payload: fin,
                        },
                    ],
                    false,
                )
            }
            _ => Err(protocol(format!("an unexpected handshake message ({typ})"))),
        }
    }

    fn server_hello(&mut self, body: &[u8]) -> Result<(), DtlsError> {
        let mut r = Reader { b: body };
        if r.take(2)? != VERSION {
            return Err(protocol("the server isn't DTLS 1.2"));
        }
        self.peer_random = r.take(32)?.try_into().expect("32 bytes");
        r.vec8()?; // session id
        let suite = Suite::from_id(r.u16()?).filter(|s| self.cfg.suites.contains(s));
        let Some(suite) = suite else {
            return Err(protocol("the server chose a suite not offered"));
        };
        if r.u8()? != 0 {
            return Err(protocol("the server chose compression"));
        }
        self.suite = Some(suite);
        Ok(())
    }

    fn server_key_exchange(&mut self, body: &[u8]) -> Result<(), DtlsError> {
        let mut r = Reader { b: body };
        r.vec16()?; // the identity hint (go2rtc ignores it too)
        if self.suite.is_some_and(Suite::ecdhe) {
            if r.u8()? != 3 {
                return Err(protocol("not a named curve"));
            }
            let curve = Curve::from_id(r.u16()?).ok_or_else(|| protocol("a curve not offered"))?;
            let point = r.vec8()?;
            let ecdh = Ecdh::new(curve)?;
            let z = ecdh.shared(point)?;
            self.master = Some(crypto::master_secret(
                &crypto::ecdhe_psk_premaster(&z, &self.cfg.psk),
                &self.local_random,
                &self.peer_random,
            ));
            self.ecdh = Some(ecdh);
        }
        Ok(())
    }

    fn client_finish(&mut self, now: Instant) -> Result<(), DtlsError> {
        let suite = self.suite.ok_or_else(|| protocol("no ServerHello"))?;
        let mut body = Vec::new();
        body.extend_from_slice(&(self.cfg.identity.len() as u16).to_be_bytes());
        body.extend_from_slice(&self.cfg.identity);
        if suite.ecdhe() {
            let ecdh = self.ecdh.as_ref().ok_or_else(|| protocol("no ServerKeyExchange"))?;
            let public = ecdh.public()?;
            body.push(public.len() as u8);
            body.extend_from_slice(&public);
        } else {
            self.master = Some(crypto::master_secret(
                &crypto::psk_premaster(&self.cfg.psk),
                &self.local_random,
                &self.peer_random,
            ));
        }
        let master = self.master.expect("made above");
        self.keys = Some(crypto::keys(suite, &master, &self.local_random, &self.peer_random, true)?);
        let cke = self.next_message(HT_CLIENT_KEY_EXCHANGE, &body);
        self.transcript.extend_from_slice(&cke);
        let verify = crypto::verify_data(&master, "client finished", &self.transcript);
        let fin = self.next_message(HT_FINISHED, &verify);
        self.transcript.extend_from_slice(&fin);
        self.phase = Phase::ClientFinished;
        self.send_flight(
            now,
            vec![
                Out {
                    epoch: 0,
                    content_type: CT_HANDSHAKE,
                    payload: cke,
                },
                Out {
                    epoch: 0,
                    content_type: CT_CCS,
                    payload: vec![1],
                },
                Out {
                    epoch: 1,
                    content_type: CT_HANDSHAKE,
                    payload: fin,
                },
            ],
            true,
        )
    }

    fn client_hello_in(&mut self, now: Instant, seq: u16, body: &[u8], full: &[u8]) -> Result<(), DtlsError> {
        let mut r = Reader { b: body };
        r.take(2)?;
        self.peer_random = r.take(32)?.try_into().expect("32 bytes");
        r.vec8()?; // session id
        let cookie = r.vec8()?.to_vec();
        let suites = r.vec16()?;
        let compression = r.vec8()?;
        let exts = if r.b.is_empty() { Vec::new() } else { extensions(r.vec16()?)? };
        r.rest();
        if self.cfg.hello_verify && cookie != self.cookie {
            // Stateless: answered at the hello's own sequence number, and
            // the cookie's hello comes next.
            let mut hvr = HVR_VERSION.to_vec();
            hvr.push(self.cookie.len() as u8);
            hvr.extend_from_slice(&self.cookie);
            let m = handshake_message(HT_HELLO_VERIFY, seq, &hvr);
            self.send_hs = seq.wrapping_add(1);
            return self.send_flight(
                now,
                vec![Out {
                    epoch: 0,
                    content_type: CT_HANDSHAKE,
                    payload: m,
                }],
                false,
            );
        }
        let offered: Vec<u16> = suites.as_chunks::<2>().0.iter().map(|c| u16::from_be_bytes(*c)).collect();
        let suite = offered
            .iter()
            .filter_map(|id| Suite::from_id(*id))
            .find(|s| self.cfg.suites.contains(s))
            .ok_or_else(|| protocol("the client offered no suite this side has"))?;
        if !compression.contains(&0) {
            return Err(protocol("the client offered no null compression"));
        }
        for (t, d) in &exts {
            match *t {
                EXT_RENEGOTIATION_INFO => self.peer_renegotiation = true,
                EXT_SUPPORTED_GROUPS if d.len() >= 2 => {
                    self.peer_groups = d[2..]
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .filter_map(|c| Curve::from_id(u16::from_be_bytes(*c)))
                        .collect();
                }
                _ => {}
            }
        }
        self.suite = Some(suite);
        self.send_hs = seq;
        self.transcript = full.to_vec();
        // ServerHello.
        let mut sh = VERSION.to_vec();
        sh.extend_from_slice(&self.local_random);
        sh.push(0);
        sh.extend_from_slice(&suite.id().to_be_bytes());
        sh.push(0);
        let mut ext = Vec::new();
        if self.peer_renegotiation {
            extension(&mut ext, EXT_RENEGOTIATION_INFO, &[0]);
        }
        if suite.ecdhe() {
            extension(&mut ext, EXT_POINT_FORMATS, &[1, 0]);
        }
        if !ext.is_empty() {
            sh.extend_from_slice(&(ext.len() as u16).to_be_bytes());
            sh.extend_from_slice(&ext);
        }
        let sh = self.next_message(HT_SERVER_HELLO, &sh);
        // ServerKeyExchange: the hint, and the curve and our point.
        let mut ske = (self.cfg.identity.len() as u16).to_be_bytes().to_vec();
        ske.extend_from_slice(&self.cfg.identity);
        if suite.ecdhe() {
            let curve = self
                .peer_groups
                .first()
                .copied()
                .ok_or_else(|| protocol("the client offered no curve this side has"))?;
            let ecdh = Ecdh::new(curve)?;
            let public = ecdh.public()?;
            ske.push(3);
            ske.extend_from_slice(&curve.id().to_be_bytes());
            ske.push(public.len() as u8);
            ske.extend_from_slice(&public);
            self.ecdh = Some(ecdh);
        }
        let ske = self.next_message(HT_SERVER_KEY_EXCHANGE, &ske);
        let done = self.next_message(HT_SERVER_HELLO_DONE, &[]);
        for m in [&sh, &ske, &done] {
            self.transcript.extend_from_slice(m);
        }
        self.phase = Phase::ServerClientFlight;
        self.send_flight(
            now,
            [sh, ske, done]
                .into_iter()
                .map(|payload| Out {
                    epoch: 0,
                    content_type: CT_HANDSHAKE,
                    payload,
                })
                .collect(),
            true,
        )
    }

    fn client_key_exchange(&mut self, body: &[u8]) -> Result<(), DtlsError> {
        let suite = self.suite.expect("chosen");
        let mut r = Reader { b: body };
        r.vec16()?; // the client's identity (one PSK here, whatever it says)
        let premaster = if suite.ecdhe() {
            let point = r.vec8()?;
            let z = self.ecdh.as_ref().ok_or_else(|| protocol("no key"))?.shared(point)?;
            crypto::ecdhe_psk_premaster(&z, &self.cfg.psk)
        } else {
            crypto::psk_premaster(&self.cfg.psk)
        };
        let master = crypto::master_secret(&premaster, &self.peer_random, &self.local_random);
        self.keys = Some(crypto::keys(suite, &master, &self.peer_random, &self.local_random, false)?);
        self.master = Some(master);
        self.timer = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs two endpoints against each other, dropping the datagrams `lose`
    /// says, until both are connected.
    fn run(client: &mut Endpoint, server: &mut Endpoint, mut lose: impl FnMut(usize, bool) -> bool) -> Result<usize, DtlsError> {
        let mut now = Instant::now();
        client.start(now)?;
        let mut n = 0;
        for _ in 0..200 {
            let mut moved = false;
            while let Some(d) = client.poll_transmit() {
                n += 1;
                moved = true;
                if !lose(n, true) {
                    server.handle(now, &d)?;
                }
            }
            while let Some(d) = server.poll_transmit() {
                n += 1;
                moved = true;
                if !lose(n, false) {
                    client.handle(now, &d)?;
                }
            }
            if client.is_connected() && server.is_connected() && !moved {
                return Ok(n);
            }
            if !moved {
                now += Duration::from_secs(1);
                client.handle_timeout(now)?;
                server.handle_timeout(now)?;
            }
        }
        Err(protocol("never connected"))
    }

    fn pair(suite: Suite, verify: bool, psk_server: &[u8]) -> (Endpoint, Endpoint) {
        let c = Endpoint::new(Config::new(Role::Client, suite, b"0123456789abcdef0123456789abcdef".to_vec())).unwrap();
        let mut sc = Config::new(Role::Server, suite, psk_server.to_vec());
        sc.hello_verify = verify;
        (c, Endpoint::new(sc).unwrap())
    }

    fn exchange(c: &mut Endpoint, s: &mut Endpoint) {
        let now = Instant::now();
        c.send(b"from the client").unwrap();
        while let Some(d) = c.poll_transmit() {
            s.handle(now, &d).unwrap();
        }
        assert_eq!(s.poll_app().as_deref(), Some(&b"from the client"[..]));
        s.send(&[7u8; 900]).unwrap();
        while let Some(d) = s.poll_transmit() {
            c.handle(now, &d).unwrap();
        }
        assert_eq!(c.poll_app(), Some(vec![7u8; 900]));
    }

    #[test]
    fn both_suites_with_and_without_a_cookie() {
        let psk = b"0123456789abcdef0123456789abcdef";
        for suite in [Suite::EcdhePskChacha20, Suite::PskAes128CbcSha256] {
            for verify in [false, true] {
                let (mut c, mut s) = pair(suite, verify, psk);
                run(&mut c, &mut s, |_, _| false).unwrap();
                assert_eq!((c.suite(), s.suite()), (Some(suite), Some(suite)));
                exchange(&mut c, &mut s);
            }
        }
    }

    #[test]
    fn a_wrong_psk_never_connects() {
        for suite in [Suite::EcdhePskChacha20, Suite::PskAes128CbcSha256] {
            let (mut c, mut s) = pair(suite, false, b"another key, not the client's...");
            // The client's Finished doesn't decrypt with the server's keys:
            // dropped, as any record that doesn't (RFC 6347 §4.1.2.7).
            assert!(run(&mut c, &mut s, |_, _| false).is_err());
            assert!(!c.is_connected() && !s.is_connected());
        }
    }

    #[test]
    fn a_finished_that_decrypts_but_differs_is_refused() {
        let (mut c, mut s) = pair(Suite::EcdhePskChacha20, false, b"0123456789abcdef0123456789abcdef");
        let now = Instant::now();
        c.start(now).unwrap();
        let hello = c.poll_transmit().unwrap();
        s.handle(now, &hello).unwrap();
        let flight = s.poll_transmit().unwrap();
        c.handle(now, &flight).unwrap();
        // The server's transcript changed under it: its Finished check fails.
        s.transcript.push(0);
        let mut got = Ok(());
        while let Some(d) = c.poll_transmit() {
            got = s.handle(now, &d);
        }
        assert_eq!(got, Err(DtlsError::BadFinished));
        let mut said = None;
        while let Some(d) = s.poll_transmit() {
            said = c.handle(now, &d).err();
        }
        assert_eq!(said, Some(DtlsError::Alert(ALERT_DECRYPT_ERROR)));
    }

    #[test]
    fn lost_datagrams_are_sent_again() {
        let psk = b"0123456789abcdef0123456789abcdef";
        for suite in [Suite::EcdhePskChacha20, Suite::PskAes128CbcSha256] {
            for drop in 1..=6 {
                let (mut c, mut s) = pair(suite, true, psk);
                run(&mut c, &mut s, |n, _| n == drop).unwrap_or_else(|e| panic!("drop {drop}: {e}"));
                exchange(&mut c, &mut s);
            }
            // The server's last flight lost: the client repeats its own, and
            // the server answers again.
            let (mut c, mut s) = pair(suite, false, psk);
            let mut server_flights = 0;
            run(&mut c, &mut s, |_, from_client| {
                if !from_client {
                    server_flights += 1;
                    return server_flights == 2;
                }
                false
            })
            .unwrap();
            exchange(&mut c, &mut s);
        }
    }

    #[test]
    fn replays_and_tampering_are_dropped() {
        let (mut c, mut s) = pair(Suite::EcdhePskChacha20, false, b"0123456789abcdef0123456789abcdef");
        run(&mut c, &mut s, |_, _| false).unwrap();
        let now = Instant::now();
        c.send(b"once").unwrap();
        let d = c.poll_transmit().unwrap();
        s.handle(now, &d).unwrap();
        s.handle(now, &d).unwrap();
        assert_eq!(s.poll_app().as_deref(), Some(&b"once"[..]));
        assert_eq!(s.poll_app(), None, "the replay was dropped");
        c.send(b"twice").unwrap();
        let mut d = c.poll_transmit().unwrap();
        let last = d.len() - 1;
        d[last] ^= 0x80;
        s.handle(now, &d).unwrap();
        assert_eq!(s.poll_app(), None, "a damaged record is dropped");
        c.close();
        let d = c.poll_transmit().unwrap();
        assert_eq!(s.handle(now, &d), Err(DtlsError::Closed));
    }

    #[test]
    fn fragments_are_put_back_together() {
        let (mut c, mut s) = pair(Suite::EcdhePskChacha20, false, b"0123456789abcdef0123456789abcdef");
        let now = Instant::now();
        c.start(now).unwrap();
        let hello = c.poll_transmit().unwrap();
        // The ClientHello as three fragments in three records, out of order.
        let msg = &hello[RECORD_HEADER..];
        let body = &msg[HS_HEADER..];
        let total = body.len();
        let cuts = [0, 30, 70, total];
        let mut records = Vec::new();
        for w in cuts.windows(2) {
            let mut m = msg[..6].to_vec();
            m.extend_from_slice(&u24(w[0]));
            m.extend_from_slice(&u24(w[1] - w[0]));
            m.extend_from_slice(&body[w[0]..w[1]]);
            let mut r = vec![CT_HANDSHAKE, 0xfe, 0xfd, 0, 0, 0, 0, 0, 0, 0, records.len() as u8];
            r.extend_from_slice(&(m.len() as u16).to_be_bytes());
            r.extend_from_slice(&m);
            records.push(r);
        }
        s.handle(now, &records[2]).unwrap();
        s.handle(now, &records[0]).unwrap();
        assert!(s.poll_transmit().is_none());
        s.handle(now, &records[1]).unwrap();
        assert!(s.poll_transmit().is_some(), "the server's flight once the hello is whole");
    }

    #[test]
    fn the_hello_looks_like_go2rtcs() {
        let mut c = Endpoint::new(Config::new(Role::Client, Suite::EcdhePskChacha20, vec![1; 32])).unwrap();
        c.start(Instant::now()).unwrap();
        let d = c.poll_transmit().unwrap();
        let body = &d[RECORD_HEADER + HS_HEADER..];
        let mut r = Reader { b: body };
        assert_eq!(r.take(2).unwrap(), VERSION);
        r.take(32).unwrap();
        assert!(r.vec8().unwrap().is_empty());
        assert!(r.vec8().unwrap().is_empty());
        assert_eq!(r.vec16().unwrap(), &[0xcc, 0xac]);
        assert_eq!(r.vec8().unwrap(), &[0]);
        let exts: Vec<u16> = extensions(r.vec16().unwrap()).unwrap().into_iter().map(|(t, _)| t).collect();
        assert_eq!(
            exts,
            [
                EXT_SIGNATURE_ALGORITHMS,
                EXT_RENEGOTIATION_INFO,
                EXT_SUPPORTED_GROUPS,
                EXT_POINT_FORMATS
            ]
        );
        assert!(!format!("{:?}", c.cfg).contains("1, 1"), "the PSK isn't printed");
    }

    #[test]
    fn the_replay_window() {
        let mut w = Window::default();
        assert!(!w.seen(5));
        w.mark(5);
        assert!(w.seen(5) && !w.seen(4) && !w.seen(6));
        w.mark(100);
        assert!(w.seen(5), "too old counts as seen");
        assert!(!w.seen(99));
        w.mark(99);
        assert!(w.seen(99) && w.seen(100));
    }
}
