//! How phones reach the hub: its addresses on the home network and on the
//! owner's VPN, the helper (rendezvous + push relay) it uses, and the ICE
//! servers for live video away from home (ADR 0008, ADR 0013).

use std::sync::Mutex;

use aws_lc_rs::hmac;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use camstead_core::api::{IceConfig, IceServer};
use chrono::{DateTime, Duration, Utc};
use tokio::sync::watch;

use crate::net::Interfaces;

/// TURN credentials last this long. Phones fetch them while they reach the
/// hub and keep them for when they need the relay, so they must outlast a
/// few days away; a removed phone can relay through TURN (never reach the
/// hub) until they end.
pub const TURN_TTL: Duration = Duration::days(7);

/// STUN servers for remote access unless the owner names others
/// (`--stun`), comma separated.
pub const DEFAULT_STUN: &str = "stun.cloudflare.com:3478,stun.l.google.com:19302";

/// A TURN server (coturn with `use-auth-secret`) and its shared secret.
#[derive(Clone)]
pub struct Turn {
    /// `turn:`/`turns:` URLs, or `host:port` (UDP and TCP are offered).
    pub urls: Vec<String>,
    pub secret: String,
}

impl std::fmt::Debug for Turn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Turn")
            .field("urls", &self.urls)
            .field("secret", &"<redacted>")
            .finish()
    }
}

#[derive(Debug, Clone, Default)]
pub struct ReachConfig {
    pub api_port: u16,
    /// Extra `host:port` the owner advertises (see `net::advertised`).
    pub advertise: Vec<String>,
    /// Rendezvous + push relay base URL; None = LAN and VPN only.
    pub helper_url: Option<String>,
    /// STUN servers (`host:port`) phones use away from home.
    pub stun: Vec<String>,
    pub turn: Option<Turn>,
}

pub struct Reach {
    cfg: ReachConfig,
    interfaces: Mutex<Interfaces>,
    /// The helper in use; follows the hub's cloud setting once started.
    helper: Mutex<watch::Receiver<Option<String>>>,
}

impl Reach {
    pub fn new(cfg: ReachConfig, interfaces: Interfaces) -> Self {
        let (_, helper) = watch::channel(cfg.helper_url.clone());
        Self {
            cfg,
            interfaces: Mutex::new(interfaces),
            helper: Mutex::new(helper),
        }
    }

    /// Follow the hub's cloud setting (`crate::cloud`) instead of the config.
    pub fn follow(&self, helper: watch::Receiver<Option<String>>) {
        *self.helper.lock().expect("poisoned") = helper;
    }

    pub fn helper_url(&self) -> Option<String> {
        self.helper.lock().expect("poisoned").borrow().clone()
    }

    pub fn interfaces(&self) -> Interfaces {
        self.interfaces.lock().expect("poisoned").clone()
    }

    /// Records the interfaces read now; true when they changed.
    pub fn set_interfaces(&self, now: Interfaces) -> bool {
        let mut cur = self.interfaces.lock().expect("poisoned");
        if *cur == now {
            return false;
        }
        *cur = now;
        true
    }

    fn with_port(&self, ips: &[std::net::IpAddr]) -> Vec<String> {
        ips.iter()
            .map(|ip| std::net::SocketAddr::new(*ip, self.cfg.api_port).to_string())
            .collect()
    }

    /// `host:port` on the home network.
    pub fn lan_addresses(&self) -> Vec<String> {
        self.with_port(&self.interfaces().lan)
    }

    /// `host:port` on the owner's VPN, then the advertised ones.
    pub fn vpn_addresses(&self) -> Vec<String> {
        let mut out = self.with_port(&self.interfaces().vpn);
        for a in &self.cfg.advertise {
            if !out.contains(a) {
                out.push(a.clone());
            }
        }
        out
    }

    /// The owner runs their own TURN server (`--turn`): Camstead's relay
    /// isn't used (ADR 0015: your own TURN stays free and unlimited).
    pub fn has_turn(&self) -> bool {
        self.cfg.turn.is_some()
    }

    /// STUN for everyone, and TURN credentials for this device when a TURN
    /// server is configured.
    pub fn ice(&self, device_id: &str, now: DateTime<Utc>) -> IceConfig {
        let expires_at = now + TURN_TTL;
        let mut ice_servers = Vec::new();
        if !self.cfg.stun.is_empty() {
            ice_servers.push(IceServer {
                urls: self.cfg.stun.iter().map(|s| stun_url(s)).collect(),
                username: None,
                credential: None,
            });
        }
        if let Some(turn) = &self.cfg.turn {
            let (username, credential) = turn_credentials(&turn.secret, device_id, expires_at);
            ice_servers.push(IceServer {
                urls: turn.urls.iter().flat_map(|u| turn_urls(u)).collect(),
                username: Some(username),
                credential: Some(credential),
            });
        }
        IceConfig {
            ice_servers,
            expires_at,
            relay: None,
        }
    }
}

fn stun_url(s: &str) -> String {
    if s.starts_with("stun:") || s.starts_with("stuns:") {
        s.to_string()
    } else {
        format!("stun:{s}")
    }
}

fn turn_urls(s: &str) -> Vec<String> {
    if s.starts_with("turn:") || s.starts_with("turns:") {
        vec![s.to_string()]
    } else {
        vec![format!("turn:{s}?transport=udp"), format!("turn:{s}?transport=tcp")]
    }
}

/// The TURN REST credentials coturn checks with `use-auth-secret`:
/// `<expiry unix seconds>:<device id>` and base64(HMAC-SHA1(secret, username)).
pub fn turn_credentials(secret: &str, device_id: &str, expires_at: DateTime<Utc>) -> (String, String) {
    let username = format!("{}:{device_id}", expires_at.timestamp());
    let key = hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, secret.as_bytes());
    let tag = hmac::sign(&key, username.as_bytes());
    (username, STANDARD.encode(tag.as_ref()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reach(turn: Option<Turn>) -> Reach {
        Reach::new(
            ReachConfig {
                api_port: 8443,
                advertise: vec!["hub.tail1234.ts.net:8443".into(), "100.101.102.103:8443".into()],
                helper_url: Some("https://helper.example.net".into()),
                stun: vec!["helper.example.net:3478".into()],
                turn,
            },
            Interfaces {
                lan: vec!["192.168.1.76".parse().unwrap()],
                vpn: vec!["100.101.102.103".parse().unwrap()],
                ..Interfaces::default()
            },
        )
    }

    #[test]
    fn addresses_carry_the_api_port_and_advertised_names() {
        let r = reach(None);
        assert_eq!(r.lan_addresses(), vec!["192.168.1.76:8443"]);
        assert_eq!(r.vpn_addresses(), vec!["100.101.102.103:8443", "hub.tail1234.ts.net:8443"]);
        assert!(!r.set_interfaces(r.interfaces()));
        assert!(r.set_interfaces(Interfaces::default()));
        assert_eq!(r.lan_addresses(), Vec::<String>::new());
        assert_eq!(r.vpn_addresses(), vec!["hub.tail1234.ts.net:8443", "100.101.102.103:8443"]);
    }

    #[test]
    fn ice_without_turn_is_stun_only() {
        let now = "2026-10-04T20:15:12Z".parse().unwrap();
        let ice = reach(None).ice("d1", now);
        assert_eq!(ice.ice_servers.len(), 1);
        assert_eq!(ice.ice_servers[0].urls, vec!["stun:helper.example.net:3478"]);
        assert_eq!(ice.expires_at, now + TURN_TTL);
    }

    #[test]
    fn turn_credentials_match_coturn() {
        // coturn's TURN REST check: base64(HMAC-SHA1(secret, "expiry:user")),
        // here computed with `printf %s '1791230112:d1' | openssl sha1 -hmac s3cret -binary | base64`.
        let at = DateTime::from_timestamp(1_791_230_112, 0).unwrap();
        let (user, pass) = turn_credentials("s3cret", "d1", at);
        assert_eq!(user, "1791230112:d1");
        assert_eq!(pass, "hMI8ncolG/uyIHBZW61m4d9yQLc=");

        let ice = reach(Some(Turn {
            urls: vec!["helper.example.net:3478".into(), "turns:helper.example.net:5349".into()],
            secret: "s3cret".into(),
        }))
        .ice("d1", at - TURN_TTL);
        let turn = &ice.ice_servers[1];
        assert_eq!(
            turn.urls,
            vec![
                "turn:helper.example.net:3478?transport=udp",
                "turn:helper.example.net:3478?transport=tcp",
                "turns:helper.example.net:5349",
            ]
        );
        assert_eq!(turn.username.as_deref(), Some("1791230112:d1"));
        assert_eq!(turn.credential.as_deref(), Some("hMI8ncolG/uyIHBZW61m4d9yQLc="));
        assert!(!format!("{turn:?}").contains("hMI8"));
    }
}
