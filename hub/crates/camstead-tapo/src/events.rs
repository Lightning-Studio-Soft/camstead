//! What a Tapo camera reports, and how the hub hears it:
//!
//! - **Detections** (motion, person, vehicle, pet) come over ONVIF with the
//!   Camera Account (`camstead-onvif`, which reads Tapo's `TPSmartEvent`
//!   item names). The local API has no event feed: Tapo sends its
//!   detections to TP-Link's cloud, which Camstead doesn't use, so a camera
//!   without a Camera Account (every battery camera, every camera behind a
//!   hub) has none here.
//! - **Doorbell presses**: a doorbell, or the hub of one, broadcasts a UDP
//!   packet on port 20005 when the button is pressed (Tapo Control,
//!   Apache-2.0: any packet from the device's address is a press).
//! - **Being there**: a camera with no event feed is asked something cheap
//!   every [`crate::client::Timing::watch`]; the feed ends when it stops
//!   answering, which is how the hub sees it go offline. A battery camera
//!   is never asked (its hub is, for the list of its cameras), so it sleeps.

use std::collections::BTreeSet;
use std::net::{IpAddr, SocketAddr};
use std::sync::Mutex;
use std::time::Duration;

use camstead_core::api::Detection;
use tokio::net::UdpSocket;
use tokio::sync::broadcast;
use tracing::{debug, info, warn};

/// Listens for doorbell presses, once for every camera.
pub struct Doorbells {
    port: u16,
    tx: broadcast::Sender<IpAddr>,
    started: Mutex<bool>,
}

impl Doorbells {
    pub fn new(port: u16) -> Self {
        Self {
            port,
            tx: broadcast::channel(64).0,
            started: Mutex::new(false),
        }
    }

    /// Presses from now on, as the sender's address. The socket opens with
    /// the first doorbell (shared with others listening on the port).
    pub fn subscribe(&self) -> broadcast::Receiver<IpAddr> {
        let rx = self.tx.subscribe();
        let mut started = self.started.lock().expect("poisoned");
        if !*started {
            match bind(self.port) {
                Ok(socket) => {
                    *started = true;
                    let tx = self.tx.clone();
                    info!(port = self.port, "listening for Tapo doorbell presses");
                    tokio::spawn(async move {
                        let mut buf = [0u8; 2048];
                        loop {
                            match socket.recv_from(&mut buf).await {
                                Ok((n, from)) => {
                                    debug!(from = %from.ip(), bytes = n, "a Tapo doorbell press");
                                    let _ = tx.send(from.ip());
                                }
                                Err(e) => {
                                    warn!("Tapo doorbell socket: {e}");
                                    tokio::time::sleep(Duration::from_secs(1)).await;
                                }
                            }
                        }
                    });
                }
                Err(e) => warn!(port = self.port, "can't hear Tapo doorbell presses: {e}"),
            }
        }
        rx
    }
}

fn bind(port: u16) -> std::io::Result<UdpSocket> {
    use socket2::{Domain, Protocol, Socket, Type};
    let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    s.set_reuse_address(true)?;
    #[cfg(all(unix, not(any(target_os = "solaris", target_os = "illumos"))))]
    s.set_reuse_port(true)?;
    s.set_broadcast(true)?;
    s.set_nonblocking(true)?;
    s.bind(&SocketAddr::from(([0, 0, 0, 0], port)).into())?;
    camstead_udp::from_std(s.into())
}

/// Whether a press from `from` is this camera's: its own address, or its
/// hub's (a hub broadcasts for its doorbell). `host` may be a name.
pub async fn resolve(host: &str) -> Option<IpAddr> {
    if let Ok(ip) = host.parse() {
        return Some(ip);
    }
    tokio::net::lookup_host((host, 0)).await.ok()?.next().map(|a| a.ip())
}

/// Detections from two places (ONVIF's and the doorbell's), as one set.
#[derive(Debug, Default)]
pub struct Merged {
    onvif: BTreeSet<Detection>,
    ring_until: Option<tokio::time::Instant>,
    shown: BTreeSet<Detection>,
}

impl Merged {
    pub fn onvif(&mut self, set: BTreeSet<Detection>) {
        self.onvif = set;
    }

    pub fn ring(&mut self, now: tokio::time::Instant, hold: Duration) {
        self.ring_until = Some(now + hold);
    }

    /// When the ring ends, if one is on.
    pub fn ring_ends(&self) -> Option<tokio::time::Instant> {
        self.ring_until
    }

    /// The set now, when it changed.
    pub fn changed(&mut self, now: tokio::time::Instant) -> Option<BTreeSet<Detection>> {
        if self.ring_until.is_some_and(|t| t <= now) {
            self.ring_until = None;
        }
        let mut set = self.onvif.clone();
        if self.ring_until.is_some() {
            set.insert(Detection::Visitor);
        }
        (set != self.shown).then(|| {
            self.shown = set.clone();
            set
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn a_press_is_a_visitor_for_a_while_beside_onvifs_detections() {
        let mut m = Merged::default();
        let now = tokio::time::Instant::now();
        m.onvif([Detection::Person].into());
        assert_eq!(m.changed(now), Some([Detection::Person].into()));
        m.ring(now, Duration::from_secs(5));
        assert_eq!(m.changed(now), Some([Detection::Person, Detection::Visitor].into()));
        assert_eq!(m.changed(now + Duration::from_secs(1)), None);
        assert_eq!(m.changed(now + Duration::from_secs(5)), Some([Detection::Person].into()));
        assert_eq!(m.ring_ends(), None);
    }

    #[tokio::test]
    async fn presses_reach_every_listener() {
        // A free port, shared as the real one is.
        let probe = camstead_udp::bind_std("127.0.0.1:0").unwrap();
        let port = probe.local_addr().unwrap().port();
        drop(probe);
        let bells = Doorbells::new(port);
        let mut a = bells.subscribe();
        let mut b = bells.subscribe();
        let sender = camstead_udp::bind_std("127.0.0.1:0").unwrap();
        sender.send_to(b"\x01", ("127.0.0.1", port)).unwrap();
        let got = tokio::time::timeout(Duration::from_secs(2), a.recv()).await.unwrap().unwrap();
        assert_eq!(got.to_string(), "127.0.0.1");
        assert!(tokio::time::timeout(Duration::from_secs(2), b.recv()).await.is_ok());
        assert_eq!(resolve("127.0.0.1").await.map(|i| i.to_string()).as_deref(), Some("127.0.0.1"));
    }
}
