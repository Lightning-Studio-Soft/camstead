//! A TURN client over UDP (RFC 8656), for a WebRTC session whose server
//! is reached only through its relay: SimpliSafe's LiveKit servers, as one
//! client found (scrypted-simplisafe's notes: without TURN the server
//! drops the session), and Kinesis cameras off the hub's network
//! (SimpliSafe's, Wyze's).
//!
//! One allocation per session on a socket of its own: Allocate with the
//! long-term credential (a `401` names the realm and nonce; a `438` a new
//! nonce), a permission per peer address before anything is sent there
//! (asked once, again every 4 minutes), Send indications out, Data
//! indications in, the allocation refreshed before its lifetime ends and
//! released when the session drops. `turns:` (TLS) servers aren't spoken.
//! Written from the RFC.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::time::Duration;

use tokio::net::UdpSocket;
use tokio::time::Instant;
use tracing::debug;

use super::stun::{self, Class, Message, Parsed, attr};

const ANSWER_WAIT: Duration = Duration::from_secs(3);
const PERMISSION_FOR: Duration = Duration::from_secs(4 * 60);

/// A TURN server from an ICE server list: `turn:host[:port][?transport=udp]`.
#[derive(Clone, PartialEq, Eq)]
pub struct Server {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub password: String,
}

impl std::fmt::Debug for Server {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Server")
            .field("host", &self.host)
            .field("port", &self.port)
            .finish_non_exhaustive()
    }
}

/// The UDP TURN servers among `urls` (`turns:` and TCP ones left out).
pub fn udp_servers(urls: &[String], username: &str, password: &str) -> Vec<Server> {
    urls.iter()
        .filter_map(|u| {
            let rest = u.trim().strip_prefix("turn:")?;
            let (hostport, query) = rest.split_once('?').unwrap_or((rest, ""));
            if query.split('&').any(|q| q.eq_ignore_ascii_case("transport=tcp")) {
                return None;
            }
            let (host, port) = match hostport.rsplit_once(':') {
                Some((h, p)) if !h.ends_with(']') || h.starts_with('[') => (h, p.parse().ok()?),
                _ => (hostport, 3478),
            };
            Some(Server {
                host: host.trim_start_matches('[').trim_end_matches(']').to_string(),
                port,
                username: username.to_string(),
                password: password.to_string(),
            })
        })
        .collect()
}

/// A STUN server's `host:port` from `stun:host[:port]`.
pub fn stun_server(url: &str) -> Option<String> {
    let rest = url.trim().strip_prefix("stun:")?;
    let rest = rest.split('?').next()?;
    Some(if rest.rsplit_once(':').is_some_and(|(_, p)| p.parse::<u16>().is_ok()) {
        rest.to_string()
    } else {
        format!("{rest}:3478")
    })
}

/// An allocation on a TURN server.
pub struct Relay {
    socket: UdpSocket,
    server: SocketAddr,
    relayed: SocketAddr,
    username: String,
    realm: String,
    nonce: String,
    key: Vec<u8>,
    refresh_at: Instant,
    permissions: HashMap<std::net::IpAddr, Instant>,
}

impl std::fmt::Debug for Relay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Relay").field("relayed", &self.relayed).finish_non_exhaustive()
    }
}

async fn ask(socket: &UdpSocket, server: SocketAddr, bytes: &[u8], id: [u8; 12]) -> Result<Parsed, String> {
    let mut buf = vec![0u8; 2048];
    for _ in 0..2 {
        socket.send_to(bytes, server).await.map_err(|e| format!("TURN: {}", e.kind()))?;
        let deadline = Instant::now() + ANSWER_WAIT;
        loop {
            let Ok(r) = tokio::time::timeout_at(deadline, socket.recv_from(&mut buf)).await else {
                break;
            };
            let (n, from) = r.map_err(|e| format!("TURN: {}", e.kind()))?;
            if from != server {
                continue;
            }
            if let Some(p) = Parsed::parse(&buf[..n])
                && p.id == id
            {
                return Ok(p);
            }
        }
    }
    Err("the TURN server didn't answer".into())
}

impl Relay {
    /// Allocates a relayed address on `server` from `local` (an address of
    /// the hub's, port 0 for any).
    pub async fn allocate(server: &Server, local: std::net::IpAddr) -> Result<Relay, String> {
        let addr = tokio::time::timeout(ANSWER_WAIT, tokio::net::lookup_host((server.host.as_str(), server.port)))
            .await
            .map_err(|_| "the TURN server's name didn't resolve".to_string())?
            .map_err(|_| "the TURN server's name didn't resolve".to_string())?
            .find(|a| a.is_ipv4() == local.is_ipv4())
            .ok_or_else(|| "no TURN address of the hub's kind".to_string())?;
        let socket = camstead_udp::bind(SocketAddr::new(local, 0))
            .await
            .map_err(|e| format!("a UDP socket for TURN: {}", e.kind()))?;
        let transport = vec![17, 0, 0, 0];
        // The first request, unauthenticated: the server names its realm and nonce.
        let id = stun::new_id();
        let first = Message::new(stun::ALLOCATE, Class::Request, id).with(attr::REQUESTED_TRANSPORT, transport.clone());
        let p = ask(&socket, addr, &first.encode(), id).await?;
        let (realm, mut nonce) = match (p.class, p.error()) {
            (Class::Error, Some(401)) => (
                p.text(attr::REALM).ok_or("the TURN server named no realm")?,
                p.text(attr::NONCE).ok_or("the TURN server gave no nonce")?,
            ),
            (Class::Success, _) => return Err("the TURN server allocated without credentials".into()),
            (_, e) => return Err(format!("the TURN server refused ({})", e.unwrap_or(0))),
        };
        let key = stun::long_term_key(&server.username, &realm, &server.password);
        for _ in 0..2 {
            let id = stun::new_id();
            let m = Message::new(stun::ALLOCATE, Class::Request, id)
                .with(attr::REQUESTED_TRANSPORT, transport.clone())
                .with(attr::USERNAME, server.username.as_bytes().to_vec())
                .with(attr::REALM, realm.as_bytes().to_vec())
                .with(attr::NONCE, nonce.as_bytes().to_vec());
            let p = ask(&socket, addr, &m.encode_signed(&key), id).await?;
            match (p.class, p.error()) {
                (Class::Success, _) => {
                    let relayed = p
                        .address(attr::XOR_RELAYED_ADDRESS)
                        .ok_or("the TURN server gave no relayed address")?;
                    let lifetime = p
                        .get(attr::LIFETIME)
                        .filter(|v| v.len() == 4)
                        .map(|v| u32::from_be_bytes([v[0], v[1], v[2], v[3]]))
                        .unwrap_or(600);
                    debug!(relayed = %relayed, lifetime, "TURN allocation");
                    return Ok(Relay {
                        socket,
                        server: addr,
                        relayed,
                        username: server.username.clone(),
                        realm,
                        nonce,
                        key,
                        refresh_at: Instant::now() + Duration::from_secs(u64::from(lifetime.max(120)) - 60),
                        permissions: HashMap::new(),
                    });
                }
                (Class::Error, Some(438)) => {
                    nonce = p.text(attr::NONCE).ok_or("the TURN server gave no nonce")?;
                }
                (Class::Error, Some(401)) => return Err("the TURN server refused the credentials".into()),
                (_, e) => return Err(format!("the TURN server refused ({})", e.unwrap_or(0))),
            }
        }
        Err("the TURN server kept the nonce stale".into())
    }

    /// The relayed address: the session's relay candidate.
    pub fn relayed(&self) -> SocketAddr {
        self.relayed
    }

    /// The hub's end of the allocation.
    pub fn local(&self) -> Option<SocketAddr> {
        self.socket.local_addr().ok()
    }

    fn signed(&self, method: u16, id: [u8; 12], attrs: Vec<(u16, Vec<u8>)>) -> Vec<u8> {
        let mut m = Message::new(method, Class::Request, id);
        m.attrs = attrs;
        m.attrs.push((attr::USERNAME, self.username.as_bytes().to_vec()));
        m.attrs.push((attr::REALM, self.realm.as_bytes().to_vec()));
        m.attrs.push((attr::NONCE, self.nonce.as_bytes().to_vec()));
        m.encode_signed(&self.key)
    }

    /// Asks for a permission for `peer`'s address, unless one is fresh.
    pub async fn permit(&mut self, peer: SocketAddr) {
        let now = Instant::now();
        if self.permissions.get(&peer.ip()).is_some_and(|t| *t > now) {
            return;
        }
        self.permissions.insert(peer.ip(), now + PERMISSION_FOR);
        let id = stun::new_id();
        let m = self.signed(
            stun::CREATE_PERMISSION,
            id,
            vec![(attr::XOR_PEER_ADDRESS, stun::xor_address_value(peer, &id))],
        );
        let _ = self.socket.send_to(&m, self.server).await;
    }

    /// Sends `data` to `peer` through the relay.
    pub async fn send_to(&mut self, data: &[u8], peer: SocketAddr) {
        self.permit(peer).await;
        let id = stun::new_id();
        let m = Message::new(stun::SEND, Class::Indication, id)
            .with(attr::XOR_PEER_ADDRESS, stun::xor_address_value(peer, &id))
            .with(attr::DATA, data.to_vec());
        let _ = self.socket.send_to(&m.encode(), self.server).await;
    }

    /// The next packet a peer sent through the relay (its address and the
    /// data); answers to the hub's own requests are read here too.
    pub async fn recv(&mut self) -> std::io::Result<Option<(SocketAddr, Vec<u8>)>> {
        let mut buf = vec![0u8; 2048];
        let (n, from) = self.socket.recv_from(&mut buf).await?;
        if from != self.server {
            return Ok(None);
        }
        let Some(p) = Parsed::parse(&buf[..n]) else { return Ok(None) };
        match (p.method, p.class) {
            (stun::DATA, Class::Indication) => {
                let peer = p.address(attr::XOR_PEER_ADDRESS);
                let data = p.get(attr::DATA).map(<[u8]>::to_vec);
                Ok(peer.zip(data))
            }
            (_, Class::Error) if p.error() == Some(438) => {
                // A stale nonce: the next request takes the new one.
                if let Some(n) = p.text(attr::NONCE) {
                    self.nonce = n;
                    self.permissions.clear();
                }
                Ok(None)
            }
            _ => Ok(None),
        }
    }

    /// When the allocation must be refreshed.
    pub fn refresh_at(&self) -> Instant {
        self.refresh_at
    }

    /// Refreshes the allocation (another 10 minutes).
    pub async fn refresh(&mut self) {
        let m = self.signed(stun::REFRESH, stun::new_id(), vec![(attr::LIFETIME, 600u32.to_be_bytes().to_vec())]);
        let _ = self.socket.send_to(&m, self.server).await;
        self.refresh_at = Instant::now() + Duration::from_secs(540);
    }

    /// Releases the allocation (a refresh with lifetime 0).
    pub async fn release(&self) {
        let m = self.signed(stun::REFRESH, stun::new_id(), vec![(attr::LIFETIME, 0u32.to_be_bytes().to_vec())]);
        let _ = self.socket.send_to(&m, self.server).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn servers_from_urls() {
        let urls = vec![
            "turn:turn.example.com:3478?transport=udp".to_string(),
            "turn:turn.example.com:443?transport=tcp".to_string(),
            "turns:turn.example.com:443?transport=tcp".to_string(),
            "turn:10.0.0.1".to_string(),
            "stun:stun.example.com:19302".to_string(),
        ];
        let s = udp_servers(&urls, "u", "p");
        assert_eq!(s.len(), 2);
        assert_eq!((s[0].host.as_str(), s[0].port), ("turn.example.com", 3478));
        assert_eq!((s[1].host.as_str(), s[1].port), ("10.0.0.1", 3478));
        let secret = udp_servers(&urls[..1], "user", "secret-pw");
        assert!(!format!("{:?}", secret[0]).contains("secret-pw"));
        assert_eq!(
            stun_server("stun:stun.example.com:19302").as_deref(),
            Some("stun.example.com:19302")
        );
        assert_eq!(stun_server("stun:stun.example.com").as_deref(), Some("stun.example.com:3478"));
        assert_eq!(stun_server("turn:x"), None);
    }
}
