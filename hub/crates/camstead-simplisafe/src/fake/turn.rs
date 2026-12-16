//! The fake's TURN server (RFC 8656 over UDP, the part a client uses):
//! Allocate with the long-term credential (`401` with a realm and nonce
//! first), CreatePermission, Send and Data indications, Refresh (lifetime
//! 0 releases). Each allocation relays through a UDP socket of its own on
//! the loopback; what it relays is counted, and the relayed addresses are
//! shared so a sender in relay-only mode can take packets from them alone.

use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};

use tokio::net::UdpSocket;

use crate::stun::{self, Class, Message, Parsed, attr};

pub const REALM: &str = "turn.simplisafe.test";
pub const NONCE: &str = "fake-turn-nonce-1";

#[derive(Debug, Default, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnStats {
    pub allocations: u32,
    pub refused: u32,
    pub permissions: u32,
    pub relayed_out: u64,
    pub relayed_in: u64,
    pub released: u32,
}

struct Allocation {
    relay: Arc<UdpSocket>,
    permitted: Arc<Mutex<HashSet<IpAddr>>>,
    task: tokio::task::JoinHandle<()>,
}

pub struct FakeTurn {
    pub addr: SocketAddr,
    pub stats: Arc<Mutex<TurnStats>>,
    /// Every relayed address handed out.
    pub relayed: Arc<Mutex<HashSet<SocketAddr>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for FakeTurn {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl FakeTurn {
    pub async fn start(port: u16, username: String, password: String) -> Self {
        let socket = Arc::new(
            camstead_udp::bind(("127.0.0.1", port))
                .await
                .expect("a port for the fake TURN server"),
        );
        let addr = socket.local_addr().unwrap();
        let stats = Arc::new(Mutex::new(TurnStats::default()));
        let relayed = Arc::new(Mutex::new(HashSet::new()));
        let task = tokio::spawn(serve(socket, username, password, Arc::clone(&stats), Arc::clone(&relayed)));
        Self {
            addr,
            stats,
            relayed,
            task,
        }
    }

    pub fn stats(&self) -> TurnStats {
        self.stats.lock().unwrap().clone()
    }
}

fn reply(p: &Parsed, class: Class, attrs: Vec<(u16, Vec<u8>)>) -> Vec<u8> {
    let mut m = Message::new(p.method, class, p.id);
    m.attrs = attrs;
    m.encode()
}

fn error(p: &Parsed, code: u16, reason: &str) -> Vec<u8> {
    let mut v = vec![0, 0, (code / 100) as u8, (code % 100) as u8];
    v.extend_from_slice(reason.as_bytes());
    reply(
        p,
        Class::Error,
        vec![
            (attr::ERROR_CODE, v),
            (attr::REALM, REALM.as_bytes().to_vec()),
            (attr::NONCE, NONCE.as_bytes().to_vec()),
        ],
    )
}

async fn serve(
    socket: Arc<UdpSocket>,
    username: String,
    password: String,
    stats: Arc<Mutex<TurnStats>>,
    relayed: Arc<Mutex<HashSet<SocketAddr>>>,
) {
    let key = stun::long_term_key(&username, REALM, &password);
    let mut allocations: HashMap<SocketAddr, Allocation> = HashMap::new();
    let mut buf = vec![0u8; 4096];
    loop {
        let Ok((n, client)) = socket.recv_from(&mut buf).await else {
            return;
        };
        let Some(p) = Parsed::parse(&buf[..n]) else { continue };
        let signed_ok =
            p.verify(&key) && p.text(attr::USERNAME).as_deref() == Some(username.as_str()) && p.text(attr::NONCE).as_deref() == Some(NONCE);
        match (p.method, p.class) {
            (stun::ALLOCATE, Class::Request) => {
                if !signed_ok {
                    if p.get(attr::MESSAGE_INTEGRITY).is_some() {
                        stats.lock().unwrap().refused += 1;
                    }
                    let _ = socket.send_to(&error(&p, 401, "Unauthorized"), client).await;
                    continue;
                }
                let relay = match allocations.get(&client) {
                    Some(a) => Arc::clone(&a.relay),
                    None => {
                        let Ok(r) = camstead_udp::bind("127.0.0.1:0").await else { continue };
                        let relay = Arc::new(r);
                        let permitted = Arc::new(Mutex::new(HashSet::new()));
                        let task = tokio::spawn(relay_in(
                            Arc::clone(&relay),
                            Arc::clone(&socket),
                            client,
                            Arc::clone(&permitted),
                            Arc::clone(&stats),
                        ));
                        relayed.lock().unwrap().insert(relay.local_addr().unwrap());
                        stats.lock().unwrap().allocations += 1;
                        allocations.insert(
                            client,
                            Allocation {
                                relay: Arc::clone(&relay),
                                permitted,
                                task,
                            },
                        );
                        relay
                    }
                };
                let at = relay.local_addr().unwrap();
                let out = reply(
                    &p,
                    Class::Success,
                    vec![
                        (attr::XOR_RELAYED_ADDRESS, stun::xor_address_value(at, &p.id)),
                        (attr::XOR_MAPPED_ADDRESS, stun::xor_address_value(client, &p.id)),
                        (attr::LIFETIME, 600u32.to_be_bytes().to_vec()),
                    ],
                );
                let _ = socket.send_to(&out, client).await;
            }
            (stun::CREATE_PERMISSION, Class::Request) => {
                let Some(a) = allocations.get(&client) else {
                    let _ = socket.send_to(&error(&p, 437, "Allocation Mismatch"), client).await;
                    continue;
                };
                if !signed_ok {
                    let _ = socket.send_to(&error(&p, 401, "Unauthorized"), client).await;
                    continue;
                }
                if let Some(peer) = p.address(attr::XOR_PEER_ADDRESS) {
                    a.permitted.lock().unwrap().insert(peer.ip());
                    stats.lock().unwrap().permissions += 1;
                }
                let _ = socket.send_to(&reply(&p, Class::Success, Vec::new()), client).await;
            }
            (stun::REFRESH, Class::Request) => {
                if !signed_ok {
                    let _ = socket.send_to(&error(&p, 401, "Unauthorized"), client).await;
                    continue;
                }
                let lifetime = p
                    .get(attr::LIFETIME)
                    .filter(|v| v.len() == 4)
                    .map(|v| u32::from_be_bytes([v[0], v[1], v[2], v[3]]));
                if lifetime == Some(0)
                    && let Some(a) = allocations.remove(&client)
                {
                    a.task.abort();
                    stats.lock().unwrap().released += 1;
                }
                let _ = socket.send_to(&reply(&p, Class::Success, Vec::new()), client).await;
            }
            (stun::SEND, Class::Indication) => {
                let Some(a) = allocations.get(&client) else { continue };
                let (Some(peer), Some(data)) = (p.address(attr::XOR_PEER_ADDRESS), p.get(attr::DATA)) else {
                    continue;
                };
                if !a.permitted.lock().unwrap().contains(&peer.ip()) {
                    continue;
                }
                if a.relay.send_to(data, peer).await.is_ok() {
                    stats.lock().unwrap().relayed_out += 1;
                }
            }
            _ => {}
        }
    }
}

/// What reaches an allocation's relayed address, to its client as Data.
async fn relay_in(
    relay: Arc<UdpSocket>,
    server: Arc<UdpSocket>,
    client: SocketAddr,
    permitted: Arc<Mutex<HashSet<IpAddr>>>,
    stats: Arc<Mutex<TurnStats>>,
) {
    let mut buf = vec![0u8; 4096];
    loop {
        let Ok((n, peer)) = relay.recv_from(&mut buf).await else { return };
        if !permitted.lock().unwrap().contains(&peer.ip()) {
            continue;
        }
        let id = stun::new_id();
        let m = Message::new(stun::DATA, Class::Indication, id)
            .with(attr::XOR_PEER_ADDRESS, stun::xor_address_value(peer, &id))
            .with(attr::DATA, buf[..n].to_vec());
        if server.send_to(&m.encode(), client).await.is_ok() {
            stats.lock().unwrap().relayed_in += 1;
        }
    }
}
