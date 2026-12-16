//! Finding HAP accessories with multicast DNS (`_hap._tcp.local`, RFC
//! 6762 and 6763): their instance name, address, port and TXT record
//! (`id` the pairing id, `md` the model, `ci` the category, `sf` 1 while
//! unpaired, `ff` the pairing features, `c#` the configuration number).
//!
//! Queries go out from a port of their own, so responders answer straight
//! back to it ("legacy unicast", which works where multicast reception is
//! filtered, as on Android without a multicast lock), and from 5353 when
//! the hub may bind it, which hears multicast answers too. A query can also
//! go to one address (`Targets::Unicast`: the fake camera in tests). Only
//! reads: nothing here pairs.

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4};
use std::time::Duration;

use socket2::{Domain, Protocol, Socket, Type};
use tokio::net::UdpSocket;
use tracing::debug;

pub const SERVICE: &str = "_hap._tcp.local";
const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);
const PORT: u16 = 5353;

const TYPE_A: u16 = 1;
const TYPE_PTR: u16 = 12;
const TYPE_TXT: u16 = 16;
const TYPE_AAAA: u16 = 28;
const TYPE_SRV: u16 = 33;

/// HAP's accessory categories the hub cares about.
pub const CATEGORY_BRIDGE: u16 = 2;
pub const CATEGORY_CAMERA: u16 = 17;
pub const CATEGORY_DOORBELL: u16 = 18;

/// Where queries go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Targets {
    /// The mDNS group on each of these interfaces (empty: the system's
    /// default one).
    Multicast(Vec<Ipv4Addr>),
    /// Straight to these responders.
    Unicast(Vec<SocketAddr>),
}

/// One HAP accessory as it advertises itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Service {
    /// The instance name (`Front Door._hap._tcp.local` → `Front Door`).
    pub name: String,
    pub target: String,
    pub addrs: Vec<IpAddr>,
    pub port: u16,
    pub txt: BTreeMap<String, String>,
}

impl Service {
    /// Its pairing id, upper-case (`AA:BB:CC:DD:EE:FF`).
    pub fn id(&self) -> Option<String> {
        self.txt.get("id").map(|s| s.trim().to_uppercase()).filter(|s| !s.is_empty())
    }

    pub fn model(&self) -> Option<String> {
        self.txt.get("md").map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
    }

    pub fn category(&self) -> Option<u16> {
        self.txt.get("ci")?.trim().parse().ok()
    }

    /// Whether it has a controller already (its `sf` flag 1 is clear).
    pub fn paired(&self) -> bool {
        self.txt
            .get("sf")
            .and_then(|s| s.trim().parse::<u8>().ok())
            .is_some_and(|f| f & 1 == 0)
    }

    /// It has Apple's authentication chip (pair-setup's method 1).
    pub fn mfi(&self) -> bool {
        self.txt
            .get("ff")
            .and_then(|s| s.trim().parse::<u8>().ok())
            .is_some_and(|f| f & 1 != 0)
    }

    /// Its IPv4 address, else its first.
    pub fn address(&self) -> Option<IpAddr> {
        self.addrs.iter().find(|a| a.is_ipv4()).or(self.addrs.first()).copied()
    }

    pub fn socket(&self) -> Option<SocketAddr> {
        Some(SocketAddr::new(self.address()?, self.port))
    }

    /// A camera or a doorbell, or a bridge whose name says it bridges
    /// cameras (Arlo's base station).
    pub fn is_camera(&self) -> bool {
        match self.category() {
            Some(CATEGORY_CAMERA | CATEGORY_DOORBELL) => true,
            Some(CATEGORY_BRIDGE) => {
                let words = format!("{} {}", self.name, self.model().unwrap_or_default()).to_lowercase();
                ["arlo", "camera", "cam "].iter().any(|w| words.contains(w)) || words.ends_with("cam")
            }
            _ => false,
        }
    }
}

// ---- DNS messages ----------------------------------------------------------

fn put_name(out: &mut Vec<u8>, name: &str) {
    for label in name.trim_end_matches('.').split('.') {
        out.push(label.len() as u8);
        out.extend_from_slice(label.as_bytes());
    }
    out.push(0);
}

/// A query for each `(name, type)`.
pub fn query(id: u16, questions: &[(&str, u16)]) -> Vec<u8> {
    let mut out = Vec::with_capacity(64);
    out.extend_from_slice(&id.to_be_bytes());
    out.extend_from_slice(&[0, 0]);
    out.extend_from_slice(&(questions.len() as u16).to_be_bytes());
    out.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
    for (name, t) in questions {
        put_name(&mut out, name);
        out.extend_from_slice(&t.to_be_bytes());
        out.extend_from_slice(&1u16.to_be_bytes());
    }
    out
}

/// A record from an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Record {
    Ptr { name: String, target: String },
    Srv { name: String, port: u16, target: String },
    Txt { name: String, entries: Vec<(String, String)> },
    A { name: String, addr: IpAddr },
}

fn read_name(msg: &[u8], mut at: usize) -> Option<(String, usize)> {
    let mut labels: Vec<String> = Vec::new();
    let mut end = None;
    for _ in 0..64 {
        let len = *msg.get(at)?;
        match len {
            0 => {
                end.get_or_insert(at + 1);
                return Some((labels.join("."), end?));
            }
            l if l & 0xc0 == 0xc0 => {
                let ptr = usize::from(u16::from_be_bytes([l & 0x3f, *msg.get(at + 1)?]));
                end.get_or_insert(at + 2);
                if ptr >= at {
                    return None;
                }
                at = ptr;
            }
            l if l < 64 => {
                let label = msg.get(at + 1..at + 1 + usize::from(l))?;
                labels.push(String::from_utf8_lossy(label).into_owned());
                at += 1 + usize::from(l);
            }
            _ => return None,
        }
    }
    None
}

/// The records of a DNS message (answers and additional records alike).
pub fn parse(msg: &[u8]) -> Option<Vec<Record>> {
    if msg.len() < 12 {
        return None;
    }
    let count = |i: usize| usize::from(u16::from_be_bytes([msg[i], msg[i + 1]]));
    let (qd, an, ns, ar) = (count(4), count(6), count(8), count(10));
    let mut at = 12;
    for _ in 0..qd {
        let (_, next) = read_name(msg, at)?;
        at = next + 4;
    }
    let mut out = Vec::new();
    for _ in 0..an + ns + ar {
        let (name, next) = read_name(msg, at)?;
        let t = u16::from_be_bytes([*msg.get(next)?, *msg.get(next + 1)?]);
        let rdlen = usize::from(u16::from_be_bytes([*msg.get(next + 8)?, *msg.get(next + 9)?]));
        let rd = next + 10;
        let data = msg.get(rd..rd + rdlen)?;
        match t {
            TYPE_PTR => out.push(Record::Ptr {
                name,
                target: read_name(msg, rd)?.0,
            }),
            TYPE_SRV if rdlen >= 7 => out.push(Record::Srv {
                name,
                port: u16::from_be_bytes([data[4], data[5]]),
                target: read_name(msg, rd + 6)?.0,
            }),
            TYPE_TXT => {
                let mut entries = Vec::new();
                let mut i = 0;
                while i < data.len() {
                    let l = usize::from(data[i]);
                    let Some(s) = data.get(i + 1..i + 1 + l) else { break };
                    let s = String::from_utf8_lossy(s);
                    let (k, v) = s.split_once('=').unwrap_or((&s, ""));
                    entries.push((k.to_ascii_lowercase(), v.to_string()));
                    i += 1 + l;
                }
                out.push(Record::Txt { name, entries });
            }
            TYPE_A if rdlen == 4 => out.push(Record::A {
                name,
                addr: IpAddr::from([data[0], data[1], data[2], data[3]]),
            }),
            TYPE_AAAA if rdlen == 16 => {
                let b: [u8; 16] = data.try_into().ok()?;
                out.push(Record::A {
                    name,
                    addr: IpAddr::from(b),
                });
            }
            _ => {}
        }
        at = rd + rdlen;
    }
    Some(out)
}

/// What answers said so far, by name.
#[derive(Debug, Default)]
struct Seen {
    instances: Vec<String>,
    srv: BTreeMap<String, (u16, String)>,
    txt: BTreeMap<String, Vec<(String, String)>>,
    addrs: BTreeMap<String, Vec<IpAddr>>,
    /// The address each instance's answer came from.
    from: BTreeMap<String, IpAddr>,
}

impl Seen {
    fn add(&mut self, records: Vec<Record>, from: IpAddr) {
        for r in records {
            match r {
                Record::Ptr { name, target } if name.eq_ignore_ascii_case(SERVICE) => {
                    if !self.instances.iter().any(|i| i.eq_ignore_ascii_case(&target)) {
                        self.instances.push(target.clone());
                    }
                    self.from.entry(target.to_lowercase()).or_insert(from);
                }
                Record::Srv { name, port, target } => {
                    self.from.entry(name.to_lowercase()).or_insert(from);
                    self.srv.insert(name.to_lowercase(), (port, target));
                }
                Record::Txt { name, entries } => {
                    self.txt.insert(name.to_lowercase(), entries);
                }
                Record::A { name, addr } => {
                    let v = self.addrs.entry(name.to_lowercase()).or_default();
                    if !v.contains(&addr) {
                        v.push(addr);
                    }
                }
                Record::Ptr { .. } => {}
            }
        }
    }

    /// Questions still to ask: an instance's SRV and TXT, a target's A.
    fn missing(&self) -> Vec<(String, u16)> {
        let mut q = Vec::new();
        for i in &self.instances {
            let k = i.to_lowercase();
            if !self.srv.contains_key(&k) {
                q.push((i.clone(), TYPE_SRV));
            }
            if !self.txt.contains_key(&k) {
                q.push((i.clone(), TYPE_TXT));
            }
            if let Some((_, target)) = self.srv.get(&k)
                && !self.addrs.contains_key(&target.to_lowercase())
            {
                q.push((target.clone(), TYPE_A));
            }
        }
        q
    }

    fn services(&self) -> Vec<Service> {
        let mut out = Vec::new();
        for i in &self.instances {
            let k = i.to_lowercase();
            let Some((port, target)) = self.srv.get(&k) else { continue };
            let mut addrs = self.addrs.get(&target.to_lowercase()).cloned().unwrap_or_default();
            // No address record: the one that answered.
            if addrs.is_empty()
                && let Some(from) = self.from.get(&k)
            {
                addrs.push(*from);
            }
            let suffix = format!(".{SERVICE}");
            let name = if i.to_lowercase().ends_with(&suffix.to_lowercase()) {
                i[..i.len() - suffix.len()].to_string()
            } else {
                i.clone()
            };
            out.push(Service {
                name: name.replace("\\032", " "),
                target: target.clone(),
                addrs,
                port: *port,
                txt: self.txt.get(&k).cloned().unwrap_or_default().into_iter().collect(),
            });
        }
        out
    }
}

/// A socket on 5353 in the group on `ifaces` (shared with the system's
/// own responder), or `None` when it can't be had.
fn group_socket(ifaces: &[Ipv4Addr]) -> Option<UdpSocket> {
    let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP)).ok()?;
    s.set_reuse_address(true).ok()?;
    #[cfg(all(unix, not(target_os = "solaris"), not(target_os = "illumos")))]
    let _ = s.set_reuse_port(true);
    s.bind(&SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, PORT).into()).ok()?;
    let mut joined = false;
    for i in ifaces.iter().copied().chain(ifaces.is_empty().then_some(Ipv4Addr::UNSPECIFIED)) {
        joined |= s.join_multicast_v4(&GROUP, &i).is_ok();
    }
    if !joined {
        return None;
    }
    s.set_nonblocking(true).ok()?;
    camstead_udp::from_std(s.into()).ok()
}

/// A socket of its own on `iface` (an ephemeral port).
fn query_socket(iface: Option<Ipv4Addr>) -> Option<UdpSocket> {
    let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP)).ok()?;
    s.bind(&SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0).into()).ok()?;
    if let Some(i) = iface {
        s.set_multicast_if_v4(&i).ok()?;
    }
    let _ = s.set_multicast_ttl_v4(255);
    s.set_nonblocking(true).ok()?;
    camstead_udp::from_std(s.into()).ok()
}

/// The hub's own IPv4 LAN addresses (no loopback), for multicast.
pub fn lan_ipv4() -> Vec<Ipv4Addr> {
    if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter(|i| !i.is_loopback())
        .filter_map(|i| match i.ip() {
            IpAddr::V4(v) if !v.is_link_local() => Some(v),
            _ => None,
        })
        .collect()
}

/// Every HAP accessory that answers within `wait`.
pub async fn browse(targets: &Targets, wait: Duration) -> Vec<Service> {
    let mut sockets: Vec<UdpSocket> = Vec::new();
    let dests: Vec<SocketAddr> = match targets {
        Targets::Unicast(list) => {
            sockets.extend(query_socket(None));
            list.clone()
        }
        Targets::Multicast(ifaces) => {
            if ifaces.is_empty() {
                sockets.extend(query_socket(None));
            }
            for i in ifaces {
                sockets.extend(query_socket(Some(*i)));
            }
            sockets.extend(group_socket(ifaces));
            vec![SocketAddr::V4(SocketAddrV4::new(GROUP, PORT))]
        }
    };
    if sockets.is_empty() {
        debug!("mDNS: no socket to ask from");
        return Vec::new();
    }
    let mut seen = Seen::default();
    let id = rand_id();
    let deadline = tokio::time::Instant::now() + wait;
    let mut asked = 0u32;
    let mut next_ask = tokio::time::Instant::now();
    let mut buf = vec![0u8; 9000];
    loop {
        let now = tokio::time::Instant::now();
        if now >= deadline {
            break;
        }
        if now >= next_ask {
            let mut questions: Vec<(String, u16)> = vec![(SERVICE.to_string(), TYPE_PTR)];
            questions.extend(seen.missing());
            let q: Vec<(&str, u16)> = questions.iter().map(|(n, t)| (n.as_str(), *t)).collect();
            let msg = query(id, &q);
            for s in &sockets {
                for d in &dests {
                    let _ = s.send_to(&msg, d).await;
                }
            }
            asked += 1;
            next_ask = now + Duration::from_millis(if asked < 3 { 300 } else { 1000 });
        }
        let until = next_ask.min(deadline);
        // Wait for any socket's datagram, or the next ask.
        let got = tokio::time::timeout_at(until, recv_any(&sockets, &mut buf)).await;
        if let Ok(Some((n, from))) = got
            && let Some(records) = parse(&buf[..n])
        {
            seen.add(records, from.ip());
        }
    }
    seen.services()
}

async fn recv_any(sockets: &[UdpSocket], buf: &mut [u8]) -> Option<(usize, SocketAddr)> {
    loop {
        let ready = futures::future::select_all(sockets.iter().map(|s| Box::pin(s.readable()))).await;
        let s = &sockets[ready.1];
        match s.try_recv_from(buf) {
            Ok(r) => return Some(r),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => continue,
            Err(_) => return None,
        }
    }
}

fn rand_id() -> u16 {
    let mut b = [0u8; 2];
    crate::crypto::random(&mut b);
    u16::from_be_bytes(b)
}

/// The accessory with pairing id `id`, browsing for at most `wait`.
pub async fn find(targets: &Targets, id: &str, wait: Duration) -> Option<Service> {
    let id = id.trim().to_uppercase();
    browse(targets, wait)
        .await
        .into_iter()
        .find(|s| s.id().as_deref() == Some(id.as_str()))
}

// ---- answering (the fake camera) --------------------------------------------

/// An answer to a query for `_hap._tcp.local` (or this instance's records):
/// PTR, SRV, TXT and A, all in the answer section, as legacy unicast
/// responders send them.
pub fn answer(id: u16, service: &Service) -> Vec<u8> {
    let instance = format!("{}.{SERVICE}", service.name);
    let mut out = Vec::with_capacity(512);
    out.extend_from_slice(&id.to_be_bytes());
    out.extend_from_slice(&[0x84, 0]);
    let addrs: Vec<Ipv4Addr> = service
        .addrs
        .iter()
        .filter_map(|a| match a {
            IpAddr::V4(v) => Some(*v),
            IpAddr::V6(_) => None,
        })
        .collect();
    out.extend_from_slice(&[0, 0]);
    out.extend_from_slice(&((3 + addrs.len()) as u16).to_be_bytes());
    out.extend_from_slice(&[0, 0, 0, 0]);
    let rr = |out: &mut Vec<u8>, name: &str, t: u16, data: &[u8]| {
        put_name(out, name);
        out.extend_from_slice(&t.to_be_bytes());
        out.extend_from_slice(&1u16.to_be_bytes());
        out.extend_from_slice(&120u32.to_be_bytes());
        out.extend_from_slice(&(data.len() as u16).to_be_bytes());
        out.extend_from_slice(data);
    };
    let mut ptr = Vec::new();
    put_name(&mut ptr, &instance);
    rr(&mut out, SERVICE, TYPE_PTR, &ptr);
    let mut srv = vec![0, 0, 0, 0];
    srv.extend_from_slice(&service.port.to_be_bytes());
    put_name(&mut srv, &service.target);
    rr(&mut out, &instance, TYPE_SRV, &srv);
    let mut txt = Vec::new();
    for (k, v) in &service.txt {
        let e = format!("{k}={v}");
        txt.push(e.len() as u8);
        txt.extend_from_slice(e.as_bytes());
    }
    rr(&mut out, &instance, TYPE_TXT, &txt);
    for a in addrs {
        rr(&mut out, &service.target, TYPE_A, &a.octets());
    }
    out
}

/// Whether a query asks about HAP accessories.
pub fn asks_for_hap(msg: &[u8]) -> Option<u16> {
    if msg.len() < 12 || msg[2] & 0x80 != 0 {
        return None;
    }
    let id = u16::from_be_bytes([msg[0], msg[1]]);
    let qd = usize::from(u16::from_be_bytes([msg[4], msg[5]]));
    let mut at = 12;
    for _ in 0..qd {
        let (name, next) = read_name(msg, at)?;
        if name.to_lowercase().ends_with(SERVICE) {
            return Some(id);
        }
        at = next + 4;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn camera() -> Service {
        Service {
            name: "Fake Cam".into(),
            target: "fake-cam.local".into(),
            addrs: vec!["10.77.0.2".parse().unwrap()],
            port: 51826,
            txt: [
                ("id", "0E:12:A7:C3:55:F0"),
                ("md", "Camstead Fake"),
                ("ci", "17"),
                ("sf", "1"),
                ("ff", "0"),
                ("c#", "1"),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        }
    }

    #[test]
    fn an_answer_reads_back_as_the_service() {
        let q = query(7, &[(SERVICE, TYPE_PTR)]);
        assert_eq!(asks_for_hap(&q), Some(7));
        let a = answer(7, &camera());
        assert_eq!(asks_for_hap(&a), None, "an answer isn't a query");
        let mut seen = Seen::default();
        seen.add(parse(&a).unwrap(), "10.77.0.2".parse().unwrap());
        assert!(seen.missing().is_empty());
        let s = seen.services();
        assert_eq!(s, vec![camera()]);
        let c = &s[0];
        assert_eq!(c.id().as_deref(), Some("0E:12:A7:C3:55:F0"));
        assert_eq!((c.category(), c.paired(), c.mfi(), c.is_camera()), (Some(17), false, false, true));
        assert_eq!(c.socket(), Some("10.77.0.2:51826".parse().unwrap()));
    }

    #[test]
    fn missing_records_are_asked_for() {
        let mut seen = Seen::default();
        seen.add(
            vec![Record::Ptr {
                name: SERVICE.into(),
                target: format!("Eve Cam.{SERVICE}"),
            }],
            "192.168.1.9".parse().unwrap(),
        );
        assert_eq!(seen.missing().len(), 2, "its SRV and TXT");
        seen.add(
            vec![Record::Srv {
                name: format!("Eve Cam.{SERVICE}"),
                port: 80,
                target: "eve.local".into(),
            }],
            "192.168.1.9".parse().unwrap(),
        );
        // No A record yet: the address that answered stands in.
        assert_eq!(seen.services()[0].addrs, vec!["192.168.1.9".parse::<IpAddr>().unwrap()]);
        assert_eq!(seen.services()[0].name, "Eve Cam");
    }

    #[test]
    fn names_with_pointers_and_categories() {
        // A compressed name pointing back to the question's.
        let mut msg = query(1, &[(SERVICE, TYPE_PTR)]);
        msg[6..8].copy_from_slice(&1u16.to_be_bytes());
        msg.extend_from_slice(&[0xc0, 12]);
        msg.extend_from_slice(&TYPE_PTR.to_be_bytes());
        msg.extend_from_slice(&[0, 1, 0, 0, 0, 120]);
        let mut rd = vec![3, b'C', b'a', b'm'];
        rd.extend_from_slice(&[0xc0, 12]);
        msg.extend_from_slice(&(rd.len() as u16).to_be_bytes());
        msg.extend_from_slice(&rd);
        let r = parse(&msg).unwrap();
        assert_eq!(
            r,
            vec![Record::Ptr {
                name: SERVICE.into(),
                target: format!("Cam.{SERVICE}")
            }]
        );
        let mut bridge = camera();
        bridge.txt.insert("ci".into(), "2".into());
        bridge.name = "Hue Bridge".into();
        bridge.txt.insert("md".into(), "BSB002".into());
        assert!(!bridge.is_camera());
        bridge.name = "Arlo Base Station".into();
        assert!(bridge.is_camera());
        bridge.txt.insert("sf".into(), "0".into());
        assert!(bridge.paired());
    }
}
