//! Advanced network settings (`contracts/hub-api.md`, "Advanced network";
//! ADR 0041): the camera's address (DHCP or a fixed one), DNS, its ports
//! and services, UPnP and its maker's P2P service.
//!
//! The hub needs some services to reach the camera at all (Reolink: HTTPS,
//! RTSP and Baichuan's port): they're `needed`, stay on and keep their port.
//! UPnP (which opens router ports) can only be switched off: Camstead never
//! forwards router ports or uses a camera maker's relay (rule 2). The
//! maker's cloud connection (P2P) is the owner's switch, either way, off
//! recommended (ADR 0043): it's how the maker's own app reaches the camera
//! away from home, and nothing in Camstead uses it.
//!
//! A new address moves the camera away from the hub; the hub follows it
//! (`camstead_hub::admin`): checks here say what's valid on its own, the hub
//! adds what only it knows (its own networks, addresses in use).

use std::net::Ipv4Addr;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::detection::revision;
use crate::driver::DriverError;

fn invalid(what: &str) -> DriverError {
    DriverError::InvalidSetting(what.into())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AddressMode {
    /// The router gives the address.
    Dhcp,
    /// A fixed address, mask and gateway.
    Static,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ServiceKind {
    Http,
    Https,
    Rtsp,
    Rtmp,
    Onvif,
    /// The maker's own protocol (Reolink's Baichuan, port 9000).
    Media,
}

/// One of the camera's services.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkService {
    pub kind: ServiceKind,
    pub enabled: bool,
    pub port: u16,
    /// The hub reaches the camera through it: it stays on, on its port.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub needed: bool,
    /// The camera has no switch for it (always on).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub always_on: bool,
}

/// What the hub is doing about a camera's new address.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MoveState {
    /// Looking for the camera where it went.
    Following,
    /// Found it there.
    Moved,
    /// Not found: the hub keeps looking now and then.
    Lost,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkMove {
    pub state: MoveState,
    pub from: String,
    /// Where it went; absent while a camera that asks the router for an
    /// address (DHCP) hasn't been found yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    #[serde(with = "crate::time")]
    pub since: DateTime<Utc>,
}

/// `GET /v1/cameras/{id}/network`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkSettings {
    pub revision: String,
    pub mode: AddressMode,
    /// The address, mask and gateway it has (from the router under DHCP).
    pub address: String,
    pub mask: String,
    pub gateway: String,
    /// DNS servers from the router.
    pub dns_auto: bool,
    pub dns_primary: String,
    #[serde(default)]
    pub dns_secondary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mac: Option<String>,
    /// `wifi` or `lan`, when the camera says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    pub services: Vec<NetworkService>,
    /// UPnP (asks the router to open ports): can only be switched off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upnp: Option<bool>,
    /// The maker's cloud connection (Reolink's UID/P2P): the owner's
    /// switch, off recommended (ADR 0043).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub p2p: Option<bool>,
    /// The hub is following the camera to a new address (not part of the
    /// revision).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moving: Option<NetworkMove>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ServicePatch {
    pub kind: ServiceKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
}

/// `PUT /v1/cameras/{id}/network`: what's left out stays.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NetworkPatch {
    pub revision: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<AddressMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mask: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gateway: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dns_auto: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dns_primary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dns_secondary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub services: Option<Vec<ServicePatch>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upnp: Option<bool>,
    // The maker's cloud connection (2026-10-17, ADR 0043).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub p2p: Option<bool>,
}

impl NetworkPatch {
    /// It changes the address, mask, gateway or DNS (the camera's link
    /// restarts: Reolink's `SetLocalLink`).
    pub fn touches_link(&self) -> bool {
        self.mode.is_some()
            || self.address.is_some()
            || self.mask.is_some()
            || self.gateway.is_some()
            || self.dns_auto.is_some()
            || self.dns_primary.is_some()
            || self.dns_secondary.is_some()
    }
}

/// Where the camera will be after a write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddressChange {
    /// Where it is.
    Same,
    /// At this fixed address.
    To(Ipv4Addr),
    /// Wherever the router puts it (DHCP).
    Unknown,
}

/// A dotted quad, strictly (no leading zeros, no shorthand).
pub fn parse_v4(s: &str) -> Option<Ipv4Addr> {
    let parts: Vec<&str> = s.split('.').collect();
    if parts.len() != 4
        || parts
            .iter()
            .any(|p| p.is_empty() || p.len() > 3 || (p.len() > 1 && p.starts_with('0')))
    {
        return None;
    }
    s.parse().ok()
}

/// A mask's prefix length when its ones are contiguous.
pub fn prefix_len(mask: Ipv4Addr) -> Option<u8> {
    let bits = u32::from(mask);
    let ones = bits.leading_ones();
    (bits.checked_shl(ones).unwrap_or(0) == 0).then_some(ones as u8)
}

/// `a` and `b` are on the same network under `mask`.
pub fn same_subnet(a: Ipv4Addr, b: Ipv4Addr, mask: Ipv4Addr) -> bool {
    u32::from(a) & u32::from(mask) == u32::from(b) & u32::from(mask)
}

/// An address a device on a home network can have: not the network's own,
/// nor its broadcast, loopback, link-local, multicast or zero.
pub fn usable_host(ip: Ipv4Addr, mask: Ipv4Addr) -> bool {
    let (bits, m) = (u32::from(ip), u32::from(mask));
    let host = bits & !m;
    !(ip.is_unspecified() || ip.is_loopback() || ip.is_link_local() || ip.is_multicast() || ip.is_broadcast()) && host != 0 && host != !m
}

/// A DNS server: a usable unicast address.
fn valid_dns(ip: Ipv4Addr) -> bool {
    !(ip.is_unspecified() || ip.is_loopback() || ip.is_multicast() || ip.is_broadcast() || ip.is_link_local())
}

impl NetworkSettings {
    pub fn sealed(mut self) -> Self {
        self.revision = String::new();
        let settings = Self {
            moving: None,
            ..self.clone()
        };
        self.revision = revision(&settings);
        self
    }

    pub fn service(&self, kind: ServiceKind) -> Option<&NetworkService> {
        self.services.iter().find(|s| s.kind == kind)
    }

    /// `patch` on these settings, checked: the settings it leads to. A
    /// fixed address must be a usable one on its gateway's network; a
    /// service the hub needs stays on, on its port; no two services share a
    /// port; UPnP only goes off.
    pub fn after(&self, patch: &NetworkPatch) -> Result<Self, DriverError> {
        if patch.revision != self.revision {
            return Err(DriverError::SettingChanged);
        }
        let mut next = self.clone();
        next.moving = None;
        if let Some(mode) = patch.mode {
            next.mode = mode;
        }
        for (slot, value) in [
            (&mut next.address, &patch.address),
            (&mut next.mask, &patch.mask),
            (&mut next.gateway, &patch.gateway),
            (&mut next.dns_primary, &patch.dns_primary),
            (&mut next.dns_secondary, &patch.dns_secondary),
        ] {
            if let Some(v) = value {
                *slot = v.trim().to_string();
            }
        }
        if let Some(auto) = patch.dns_auto {
            next.dns_auto = auto;
        }
        if next.mode == AddressMode::Dhcp && (patch.address.is_some() || patch.mask.is_some() || patch.gateway.is_some()) {
            return Err(invalid("the router gives the address under DHCP"));
        }
        if next.mode == AddressMode::Static {
            let ip = parse_v4(&next.address).ok_or_else(|| invalid("the address isn't an IPv4 address"))?;
            let mask = parse_v4(&next.mask).ok_or_else(|| invalid("the mask isn't an IPv4 mask"))?;
            let gateway = parse_v4(&next.gateway).ok_or_else(|| invalid("the gateway isn't an IPv4 address"))?;
            let prefix = prefix_len(mask).ok_or_else(|| invalid("the mask's ones aren't contiguous"))?;
            if !(8..=30).contains(&prefix) {
                return Err(invalid("a home network's mask is /8 to /30"));
            }
            if !usable_host(ip, mask) {
                return Err(invalid("the address can't be a device's"));
            }
            if !usable_host(gateway, mask) || !same_subnet(ip, gateway, mask) {
                return Err(invalid("the gateway must be on the camera's network"));
            }
            if ip == gateway {
                return Err(invalid("the address is the gateway's"));
            }
            if next.dns_auto {
                return Err(invalid("a fixed address needs its DNS servers"));
            }
        }
        if !next.dns_auto {
            let primary = parse_v4(&next.dns_primary).ok_or_else(|| invalid("the DNS server isn't an IPv4 address"))?;
            if !valid_dns(primary) {
                return Err(invalid("the DNS server can't be that address"));
            }
            if !next.dns_secondary.is_empty() {
                let secondary = parse_v4(&next.dns_secondary).ok_or_else(|| invalid("the second DNS server isn't an IPv4 address"))?;
                if !valid_dns(secondary) {
                    return Err(invalid("the second DNS server can't be that address"));
                }
            }
        }
        if let Some(services) = &patch.services {
            let mut seen = std::collections::BTreeSet::new();
            for p in services {
                if !seen.insert(p.kind) {
                    return Err(invalid("each service once"));
                }
                let s = next
                    .services
                    .iter_mut()
                    .find(|s| s.kind == p.kind)
                    .ok_or_else(|| DriverError::Unsupported("this service".into()))?;
                if let Some(on) = p.enabled {
                    if s.needed && !on {
                        return Err(invalid("the hub needs this service"));
                    }
                    if s.always_on && !on {
                        return Err(invalid("this service can't be switched off"));
                    }
                    s.enabled = on;
                }
                if let Some(port) = p.port {
                    if port == 0 {
                        return Err(invalid("a port is 1-65535"));
                    }
                    if s.needed && port != s.port {
                        return Err(invalid("the hub needs this service on its port"));
                    }
                    s.port = port;
                }
            }
            let mut ports = std::collections::BTreeSet::new();
            if !next.services.iter().all(|s| ports.insert(s.port)) {
                return Err(invalid("two services can't share a port"));
            }
        }
        match patch.upnp {
            Some(true) if self.upnp != Some(true) => {
                return Err(invalid("Camstead never opens router ports"));
            }
            Some(on) => {
                if self.upnp.is_none() {
                    return Err(DriverError::Unsupported("UPnP".into()));
                }
                next.upnp = Some(on);
            }
            None => {}
        }
        // The maker's cloud connection: the owner's, either way (ADR 0043).
        if let Some(on) = patch.p2p {
            if self.p2p.is_none() {
                return Err(DriverError::Unsupported("the maker's cloud connection".into()));
            }
            next.p2p = Some(on);
        }
        Ok(next.sealed())
    }

    /// Where the camera goes with `next` (from [`Self::after`]).
    pub fn address_change(&self, next: &Self) -> AddressChange {
        match next.mode {
            AddressMode::Dhcp if self.mode == AddressMode::Dhcp => AddressChange::Same,
            AddressMode::Dhcp => AddressChange::Unknown,
            AddressMode::Static => match parse_v4(&next.address) {
                Some(_) if self.mode == AddressMode::Static && next.address == self.address => AddressChange::Same,
                // Pinning the address the router gave is no move.
                Some(ip) if parse_v4(&self.address) == Some(ip) => AddressChange::Same,
                Some(ip) => AddressChange::To(ip),
                None => AddressChange::Unknown,
            },
        }
    }

    /// Whether `next` (read back) has what was asked: the link only when it
    /// stayed where it was.
    pub fn shows(&self, next: &Self) -> bool {
        let same_services = next
            .services
            .iter()
            .all(|n| self.service(n.kind).is_some_and(|s| s.enabled == n.enabled && s.port == n.port));
        same_services
            && self.upnp == next.upnp
            // A P2P read that failed says nothing either way.
            && self.p2p.zip(next.p2p).is_none_or(|(a, b)| a == b)
            && self.mode == next.mode
            && self.dns_auto == next.dns_auto
            && (next.dns_auto || (self.dns_primary == next.dns_primary && self.dns_secondary == next.dns_secondary))
            && (next.mode == AddressMode::Dhcp || (self.address == next.address && self.mask == next.mask && self.gateway == next.gateway))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn service(kind: ServiceKind, enabled: bool, port: u16, needed: bool) -> NetworkService {
        NetworkService {
            kind,
            enabled,
            port,
            needed,
            always_on: kind == ServiceKind::Media,
        }
    }

    /// The reset E1 Pro (2026-10-17), with made-up identifiers.
    fn settings() -> NetworkSettings {
        NetworkSettings {
            revision: String::new(),
            mode: AddressMode::Dhcp,
            address: "192.168.1.157".into(),
            mask: "255.255.255.0".into(),
            gateway: "192.168.1.1".into(),
            dns_auto: true,
            dns_primary: "192.168.1.1".into(),
            dns_secondary: "192.168.1.1".into(),
            mac: Some("ec:71:db:00:00:01".into()),
            link: Some("wifi".into()),
            services: vec![
                service(ServiceKind::Http, false, 80, false),
                service(ServiceKind::Https, true, 443, true),
                service(ServiceKind::Rtsp, true, 554, true),
                service(ServiceKind::Rtmp, false, 1935, false),
                service(ServiceKind::Onvif, false, 8000, false),
                service(ServiceKind::Media, true, 9000, true),
            ],
            upnp: Some(false),
            p2p: Some(true),
            moving: None,
        }
        .sealed()
    }

    fn patch(s: &NetworkSettings) -> NetworkPatch {
        NetworkPatch {
            revision: s.revision.clone(),
            mode: None,
            address: None,
            mask: None,
            gateway: None,
            dns_auto: None,
            dns_primary: None,
            dns_secondary: None,
            services: None,
            upnp: None,
            p2p: None,
        }
    }

    #[test]
    fn addresses_are_strict_dotted_quads() {
        assert_eq!(parse_v4("192.168.1.157"), Some(Ipv4Addr::new(192, 168, 1, 157)));
        for bad in [
            "192.168.1",
            "192.168.1.1.1",
            "192.168.01.1",
            "192.168.1.256",
            "a.b.c.d",
            " 1.2.3.4",
            "",
        ] {
            assert_eq!(parse_v4(bad), None, "{bad}");
        }
        assert_eq!(prefix_len(Ipv4Addr::new(255, 255, 255, 0)), Some(24));
        assert_eq!(prefix_len(Ipv4Addr::new(255, 255, 0, 255)), None);
        assert_eq!(prefix_len(Ipv4Addr::new(0, 0, 0, 0)), Some(0));
        let m = Ipv4Addr::new(255, 255, 255, 0);
        assert!(usable_host(Ipv4Addr::new(192, 168, 1, 50), m));
        for bad in [
            [192, 168, 1, 0],
            [192, 168, 1, 255],
            [127, 0, 0, 1],
            [169, 254, 1, 1],
            [224, 0, 0, 1],
            [0, 0, 0, 0],
        ] {
            assert!(!usable_host(Ipv4Addr::from(bad), m), "{bad:?}");
        }
    }

    #[test]
    fn a_fixed_address_is_checked_and_says_where_the_camera_goes() {
        let s = settings();
        let fixed = NetworkPatch {
            mode: Some(AddressMode::Static),
            address: Some("192.168.1.60".into()),
            dns_auto: Some(false),
            ..patch(&s)
        };
        let next = s.after(&fixed).unwrap();
        assert_eq!(s.address_change(&next), AddressChange::To(Ipv4Addr::new(192, 168, 1, 60)));
        assert!(next.shows(&next) && !s.shows(&next));
        // Pinning the address the router gave isn't a move.
        let pin = NetworkPatch {
            mode: Some(AddressMode::Static),
            dns_auto: Some(false),
            ..patch(&s)
        };
        assert_eq!(s.address_change(&s.after(&pin).unwrap()), AddressChange::Same);
        // Back to DHCP: the router decides.
        let back = NetworkPatch {
            mode: Some(AddressMode::Dhcp),
            dns_auto: Some(true),
            ..patch(&next)
        };
        assert_eq!(next.address_change(&next.after(&back).unwrap()), AddressChange::Unknown);
        for bad in [
            NetworkPatch {
                address: Some("192.168.1.60".into()),
                ..patch(&s)
            },
            NetworkPatch {
                address: Some("192.168.2.60".into()),
                ..fixed.clone()
            },
            NetworkPatch {
                address: Some("192.168.1.255".into()),
                ..fixed.clone()
            },
            NetworkPatch {
                address: Some("192.168.1.1".into()),
                ..fixed.clone()
            },
            NetworkPatch {
                mask: Some("255.0.255.0".into()),
                ..fixed.clone()
            },
            NetworkPatch {
                mask: Some("255.255.255.254".into()),
                ..fixed.clone()
            },
            NetworkPatch {
                gateway: Some("10.0.0.1".into()),
                ..fixed.clone()
            },
            NetworkPatch {
                dns_auto: Some(true),
                ..fixed.clone()
            },
            NetworkPatch {
                dns_primary: Some("8.8.8".into()),
                ..fixed.clone()
            },
            NetworkPatch {
                dns_secondary: Some("0.0.0.0".into()),
                ..fixed.clone()
            },
        ] {
            assert!(matches!(s.after(&bad), Err(DriverError::InvalidSetting(_))), "{bad:?}");
        }
        let stale = NetworkPatch {
            revision: "x".into(),
            ..patch(&s)
        };
        assert_eq!(s.after(&stale), Err(DriverError::SettingChanged));
    }

    #[test]
    fn the_hubs_services_stay_and_router_ports_stay_shut() {
        let s = settings();
        let svc = |kind, enabled: Option<bool>, port: Option<u16>| NetworkPatch {
            services: Some(vec![ServicePatch { kind, enabled, port }]),
            ..patch(&s)
        };
        // Optional services: on, off, another port.
        let onvif = s.after(&svc(ServiceKind::Onvif, Some(true), Some(8001))).unwrap();
        assert_eq!(onvif.service(ServiceKind::Onvif).map(|o| (o.enabled, o.port)), Some((true, 8001)));
        assert_eq!(s.address_change(&onvif), AddressChange::Same);
        for bad in [
            svc(ServiceKind::Https, Some(false), None),
            svc(ServiceKind::Rtsp, None, Some(8554)),
            svc(ServiceKind::Media, Some(false), None),
            svc(ServiceKind::Http, Some(true), Some(443)),
            svc(ServiceKind::Http, None, Some(0)),
        ] {
            assert!(matches!(s.after(&bad), Err(DriverError::InvalidSetting(_))), "{bad:?}");
        }
        // UPnP only goes off.
        let upnp_on = NetworkPatch {
            upnp: Some(true),
            ..patch(&s)
        };
        assert!(matches!(s.after(&upnp_on), Err(DriverError::InvalidSetting(_))));
        let mut open = settings();
        open.upnp = Some(true);
        let open = open.sealed();
        let off = NetworkPatch {
            upnp: Some(false),
            ..patch(&open)
        };
        assert_eq!(open.after(&off).unwrap().upnp, Some(false));
    }

    #[test]
    fn the_makers_cloud_connection_is_the_owners_switch() {
        let s = settings();
        let off = s
            .after(&NetworkPatch {
                p2p: Some(false),
                ..patch(&s)
            })
            .unwrap();
        assert_eq!(off.p2p, Some(false));
        assert_ne!(off.revision, s.revision);
        assert_eq!(s.address_change(&off), AddressChange::Same);
        assert!(off.shows(&off) && !off.shows(&s));
        // Back on: the owner's camera, the owner's choice.
        let on = off
            .after(&NetworkPatch {
                p2p: Some(true),
                ..patch(&off)
            })
            .unwrap();
        assert_eq!(on.p2p, Some(true));
        // A read that couldn't tell says nothing either way.
        let unknown = NetworkSettings { p2p: None, ..off.clone() }.sealed();
        assert!(off.shows(&unknown));
        // A camera without one.
        assert!(matches!(
            unknown.after(&NetworkPatch {
                p2p: Some(false),
                ..patch(&unknown)
            }),
            Err(DriverError::Unsupported(_))
        ));
        let parsed: NetworkPatch = serde_json::from_value(serde_json::json!({ "revision": "x", "p2p": false })).unwrap();
        assert_eq!(parsed.p2p, Some(false));
    }

    #[test]
    fn a_move_isnt_part_of_the_revision() {
        let s = settings();
        let moving = NetworkSettings {
            moving: Some(NetworkMove {
                state: MoveState::Following,
                from: "192.168.1.157".into(),
                to: None,
                since: DateTime::from_timestamp(0, 0).unwrap(),
            }),
            ..s.clone()
        }
        .sealed();
        assert_eq!(moving.revision, s.revision);
    }
}
