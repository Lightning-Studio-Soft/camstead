//! Finding Matter devices on the home network over multicast DNS:
//! commissionable ones (`_matterc._udp`, narrowed by the setup code's
//! discriminator: `_L<long>` or `_S<short>`) when the owner gave no
//! address, and a camera's operational record (`_matter._tcp`,
//! `<compressed fabric>-<node>`) when it moved.
//!
//! Queries go as legacy unicast (RFC 6762 §6.7): from an ephemeral port to
//! 224.0.0.251:5353 on each of the hub's LAN addresses, and responders
//! answer to that port. The hub never binds 5353 (Avahi or Bonjour may
//! hold it) and never answers anyone. IPv4 only for now.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

use tracing::debug;

use crate::code::Discriminator;

const MDNS: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(224, 0, 0, 251)), 5353);
const PTR: u16 = 12;
const TXT: u16 = 16;
const A: u16 = 1;
const SRV: u16 = 33;
const ANY: u16 = 255;

/// A Matter node that answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub addr: SocketAddr,
    pub instance: String,
    /// `D`: the whole discriminator (commissionable nodes).
    pub discriminator: Option<u16>,
    /// `CM`: its commissioning window (0 closed, 1 basic, 2 enhanced).
    pub window: Option<u8>,
    /// `T` says it takes TCP.
    pub tcp: bool,
    /// `DN`: its name, if it gives one.
    pub name: Option<String>,
}

/// One record of an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Record {
    Ptr { name: String, target: String },
    Srv { name: String, port: u16, target: String },
    Txt { name: String, entries: Vec<(String, String)> },
    A { name: String, addr: Ipv4Addr },
}

/// A query for `name`, `qtype`.
fn query(id: u16, questions: &[(&str, u16)]) -> Vec<u8> {
    let mut q = Vec::with_capacity(64);
    q.extend_from_slice(&id.to_be_bytes());
    q.extend_from_slice(&[0, 0]);
    q.extend_from_slice(&(questions.len() as u16).to_be_bytes());
    q.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
    for (name, qtype) in questions {
        for label in name.trim_end_matches('.').split('.') {
            let label = &label.as_bytes()[..label.len().min(63)];
            q.push(label.len() as u8);
            q.extend_from_slice(label);
        }
        q.push(0);
        q.extend_from_slice(&qtype.to_be_bytes());
        q.extend_from_slice(&1u16.to_be_bytes());
    }
    q
}

/// A name at `at` (with compression); the offset after it.
fn read_name(msg: &[u8], mut at: usize) -> Option<(String, usize)> {
    let mut labels = Vec::new();
    let mut end = None;
    for _ in 0..64 {
        let len = *msg.get(at)? as usize;
        if len == 0 {
            end.get_or_insert(at + 1);
            return Some((labels.join("."), end?));
        }
        if len & 0xC0 == 0xC0 {
            let ptr = ((len & 0x3F) << 8) | *msg.get(at + 1)? as usize;
            end.get_or_insert(at + 2);
            at = ptr;
            continue;
        }
        let label = msg.get(at + 1..at + 1 + len)?;
        labels.push(String::from_utf8_lossy(label).into_owned());
        at += 1 + len;
    }
    None
}

/// The records of a response.
fn parse(msg: &[u8]) -> Vec<Record> {
    let mut out = Vec::new();
    let count = |i: usize| msg.get(i..i + 2).map(|b| u16::from_be_bytes([b[0], b[1]]) as usize).unwrap_or(0);
    if msg.len() < 12 || msg[2] & 0x80 == 0 {
        return out;
    }
    let (qd, records) = (count(4), count(6) + count(8) + count(10));
    let mut at = 12;
    for _ in 0..qd {
        let Some((_, next)) = read_name(msg, at) else { return out };
        at = next + 4;
    }
    for _ in 0..records {
        let Some((name, next)) = read_name(msg, at) else { return out };
        let Some(head) = msg.get(next..next + 10) else { return out };
        let rtype = u16::from_be_bytes([head[0], head[1]]);
        let len = u16::from_be_bytes([head[8], head[9]]) as usize;
        let data_at = next + 10;
        let Some(data) = msg.get(data_at..data_at + len) else { return out };
        match rtype {
            PTR => {
                if let Some((target, _)) = read_name(msg, data_at) {
                    out.push(Record::Ptr { name, target });
                }
            }
            SRV if len >= 7 => {
                let port = u16::from_be_bytes([data[4], data[5]]);
                if let Some((target, _)) = read_name(msg, data_at + 6) {
                    out.push(Record::Srv { name, port, target });
                }
            }
            TXT => {
                let mut entries = Vec::new();
                let mut i = 0;
                while i < data.len() {
                    let l = data[i] as usize;
                    let Some(e) = data.get(i + 1..i + 1 + l) else { break };
                    let e = String::from_utf8_lossy(e);
                    if let Some((k, v)) = e.split_once('=') {
                        entries.push((k.to_string(), v.to_string()));
                    }
                    i += 1 + l;
                }
                out.push(Record::Txt { name, entries });
            }
            A if len == 4 => out.push(Record::A {
                name,
                addr: Ipv4Addr::new(data[0], data[1], data[2], data[3]),
            }),
            _ => {}
        }
        at = data_at + len;
    }
    out
}

fn same(a: &str, b: &str) -> bool {
    a.trim_end_matches('.').eq_ignore_ascii_case(b.trim_end_matches('.'))
}

/// The nodes the records describe (instances with a port and an address).
fn nodes(records: &[Record], service: &str) -> Vec<Found> {
    let mut instances: Vec<String> = records
        .iter()
        .filter_map(|r| match r {
            Record::Ptr { target, .. } if target.to_ascii_lowercase().ends_with(service) => Some(target.clone()),
            Record::Srv { name, .. } if name.to_ascii_lowercase().ends_with(service) => Some(name.clone()),
            _ => None,
        })
        .collect();
    instances.sort();
    instances.dedup_by(|a, b| same(a, b));
    let mut out = Vec::new();
    for instance in instances {
        let Some((port, target)) = records.iter().find_map(|r| match r {
            Record::Srv { name, port, target } if same(name, &instance) => Some((*port, target.clone())),
            _ => None,
        }) else {
            continue;
        };
        let Some(ip) = records.iter().find_map(|r| match r {
            Record::A { name, addr } if same(name, &target) => Some(*addr),
            _ => None,
        }) else {
            continue;
        };
        let txt: HashMap<String, String> = records
            .iter()
            .filter_map(|r| match r {
                Record::Txt { name, entries } if same(name, &instance) => Some(entries.clone()),
                _ => None,
            })
            .flatten()
            .collect();
        out.push(Found {
            addr: SocketAddr::new(IpAddr::V4(ip), port),
            instance: instance.trim_end_matches('.').to_string(),
            discriminator: txt.get("D").and_then(|d| d.parse().ok()),
            window: txt.get("CM").and_then(|d| d.parse().ok()),
            tcp: txt.get("T").and_then(|t| t.parse::<u8>().ok()).is_some_and(|t| t & 0x4 != 0),
            name: txt.get("DN").cloned(),
        });
    }
    out
}

/// Asks `questions` on each LAN address and collects answers for `wait`.
async fn ask(lan: &[IpAddr], questions: &[(&str, u16)], wait: Duration) -> Vec<Record> {
    let mut sockets = Vec::new();
    for ip in lan {
        let IpAddr::V4(v4) = ip else { continue };
        if v4.is_loopback() {
            continue;
        }
        let made = (|| {
            let s = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::DGRAM, Some(socket2::Protocol::UDP))?;
            s.bind(&SocketAddr::new(*ip, 0).into())?;
            s.set_multicast_if_v4(v4)?;
            s.set_multicast_ttl_v4(255)?;
            s.set_nonblocking(true)?;
            Ok::<_, std::io::Error>(std::net::UdpSocket::from(s))
        })();
        let Ok(s) = made else { continue };
        if let Ok(s) = camstead_udp::from_std(s) {
            sockets.push(s);
        }
    }
    let id: u16 = rand::random();
    let msg = query(id, questions);
    for s in &sockets {
        if let Err(e) = s.send_to(&msg, MDNS).await {
            debug!("an mDNS query: {e}");
        }
    }
    let deadline = tokio::time::Instant::now() + wait;
    // Every interface's answers at once, until the deadline.
    let each = sockets.iter().map(|s| async move {
        let mut records = Vec::new();
        let mut buf = vec![0u8; 9000];
        while let Ok(Ok((n, _))) = tokio::time::timeout_at(deadline, s.recv_from(&mut buf)).await {
            records.extend(parse(&buf[..n]));
        }
        records
    });
    futures::future::join_all(each).await.into_iter().flatten().collect()
}

/// Commissionable Matter devices whose discriminator the code names,
/// with an open window first.
pub async fn commissionable(filter: Discriminator, lan: &[IpAddr], wait: Duration) -> Vec<Found> {
    let service = "_matterc._udp.local";
    let sub = format!("{}._sub.{service}", filter.subtype());
    let mut records = ask(lan, &[(sub.as_str(), PTR)], wait).await;
    let mut found = nodes(&records, service);
    // Instances that answered without their address: ask for it.
    let missing: Vec<String> = records
        .iter()
        .filter_map(|r| match r {
            Record::Ptr { target, .. } if !found.iter().any(|f| same(&f.instance, target)) => Some(target.clone()),
            _ => None,
        })
        .collect();
    if !missing.is_empty() {
        let questions: Vec<(&str, u16)> = missing.iter().map(|m| (m.as_str(), ANY)).collect();
        records.extend(ask(lan, &questions, wait).await);
        found = nodes(&records, service);
    }
    found.retain(|f| f.discriminator.is_some_and(|d| filter.matches(d)));
    found.sort_by_key(|f| f.window.unwrap_or(0) == 0);
    found
}

/// Where the camera `node` of the fabric `compressed` answers now.
pub async fn operational(compressed: u64, node: u64, lan: &[IpAddr], wait: Duration) -> Option<Found> {
    let instance = format!("{compressed:016X}-{node:016X}._matter._tcp.local");
    let records = ask(lan, &[(instance.as_str(), ANY)], wait).await;
    let mut found = nodes(&records, "_matter._tcp.local");
    if found.is_empty()
        && let Some(target) = records.iter().find_map(|r| match r {
            Record::Srv { target, .. } => Some(target.clone()),
            _ => None,
        })
    {
        let mut more = records.clone();
        more.extend(ask(lan, &[(target.as_str(), A)], wait).await);
        found = nodes(&more, "_matter._tcp.local");
    }
    found.into_iter().next()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A response as a commissionable camera sends it: PTR, SRV, TXT, A.
    fn response() -> Vec<u8> {
        let mut m = vec![0, 1, 0x84, 0, 0, 0, 0, 4, 0, 0, 0, 0];
        let name = |m: &mut Vec<u8>, s: &str| {
            for l in s.split('.') {
                m.push(l.len() as u8);
                m.extend_from_slice(l.as_bytes());
            }
            m.push(0);
        };
        let rr = |m: &mut Vec<u8>, t: u16, data: &[u8]| {
            m.extend_from_slice(&t.to_be_bytes());
            m.extend_from_slice(&[0, 1, 0, 0, 0, 120]);
            m.extend_from_slice(&(data.len() as u16).to_be_bytes());
            m.extend_from_slice(data);
        };
        name(&mut m, "_S15._sub._matterc._udp.local");
        let at_instance = m.len() + 10;
        let mut target = Vec::new();
        name(&mut target, "ABCDEF0123456789._matterc._udp.local");
        rr(&mut m, PTR, &target);
        // The SRV's name compressed to the PTR's target.
        m.extend_from_slice(&[0xC0 | (at_instance >> 8) as u8, at_instance as u8]);
        let mut srv = vec![0, 0, 0, 0, 0x15, 0xA4];
        name(&mut srv, "cam.local");
        rr(&mut m, SRV, &srv);
        m.extend_from_slice(&[0xC0 | (at_instance >> 8) as u8, at_instance as u8]);
        let mut txt = Vec::new();
        for e in ["D=3840", "CM=1", "T=6", "DN=Doorbell"] {
            txt.push(e.len() as u8);
            txt.extend_from_slice(e.as_bytes());
        }
        rr(&mut m, TXT, &txt);
        name(&mut m, "cam.local");
        rr(&mut m, A, &[192, 168, 1, 77]);
        m
    }

    #[test]
    fn a_commissionable_camera_is_read_from_its_answer() {
        let records = parse(&response());
        assert_eq!(records.len(), 4, "{records:?}");
        let found = nodes(&records, "_matterc._udp.local");
        assert_eq!(
            found,
            vec![Found {
                addr: "192.168.1.77:5540".parse().unwrap(),
                instance: "ABCDEF0123456789._matterc._udp.local".into(),
                discriminator: Some(3840),
                window: Some(1),
                tcp: true,
                name: Some("Doorbell".into()),
            }]
        );
        assert!(Discriminator::Short(15).matches(3840));
    }

    #[test]
    fn queries_and_bad_answers() {
        let q = query(7, &[("_L3840._sub._matterc._udp.local", PTR)]);
        assert_eq!(&q[..6], &[0, 7, 0, 0, 0, 1]);
        assert_eq!(read_name(&q, 12).unwrap().0, "_L3840._sub._matterc._udp.local");
        assert!(parse(&q).is_empty(), "a query isn't an answer");
        assert!(parse(&[0xFF; 5]).is_empty());
        let mut looped = response();
        let n = looped.len();
        looped[n - 15] = 0xC0;
        let _ = parse(&looped);
    }
}
