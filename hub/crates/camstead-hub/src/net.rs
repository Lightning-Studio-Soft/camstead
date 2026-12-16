//! The hub's addresses (home network and the owner's VPN) and camera discovery.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

use futures::StreamExt;
use futures::stream::FuturesUnordered;

/// The hub's IPv4 addresses, split by how a phone reaches them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Interfaces {
    /// The home network (no loopback, link-local, container bridges or VPNs),
    /// physical adapters first: a virtual machine's adapter (WSL, Hyper-V,
    /// VirtualBox, VMware, a bridge) comes after them, so the pairing QR
    /// and the phone try the Wi-Fi or Ethernet address first.
    pub lan: Vec<IpAddr>,
    /// The owner's VPN: Tailscale, WireGuard or ZeroTier interfaces, and
    /// Tailscale's 100.64.0.0/10 range on any interface.
    pub vpn: Vec<IpAddr>,
}

impl Interfaces {
    /// Every address, LAN first.
    pub fn all(&self) -> Vec<IpAddr> {
        self.lan.iter().chain(&self.vpn).copied().collect()
    }
}

/// Reads the interfaces now (addresses change with DHCP and when a VPN
/// comes up after the hub).
pub fn interfaces() -> Interfaces {
    let Ok(ifaces) = if_addrs::get_if_addrs() else {
        return Interfaces::default();
    };
    classify(ifaces.into_iter().map(|i| (i.name.clone(), i.ip())))
}

/// The hub's LAN IPv4 addresses.
pub fn lan_ips() -> Vec<IpAddr> {
    interfaces().lan
}

fn classify(ifaces: impl Iterator<Item = (String, IpAddr)>) -> Interfaces {
    let mut out = Interfaces::default();
    let mut lan = Vec::new();
    for (name, ip) in ifaces {
        let IpAddr::V4(v4) = ip else { continue };
        if v4.is_loopback() || v4.is_link_local() || v4.is_unspecified() {
            continue;
        }
        if is_vpn(&name) || is_tailscale_range(v4) {
            out.vpn.push(ip);
        } else if !is_virtual(&name) {
            lan.push((is_virtual_adapter(&name), ip));
        }
    }
    lan.sort();
    for (_, ip) in lan {
        if !out.lan.contains(&ip) {
            out.lan.push(ip);
        }
    }
    out.vpn.sort();
    out.vpn.dedup();
    out
}

fn is_virtual(name: &str) -> bool {
    ["docker", "br-", "veth", "virbr", "vboxnet", "vmnet", "podman", "cni"]
        .iter()
        .any(|p| name.starts_with(p))
}

/// A virtual machine's or container's adapter that may still carry the home
/// network, so ranked after the physical ones rather than dropped: Hyper-V
/// and WSL ("vEthernet (WSL (Hyper-V firewall))"; a Hyper-V external switch
/// holds the PC's own LAN address), Docker Desktop, VirtualBox, VMware, and
/// bridges and veths (a Linux `br0` or macOS `bridge100` can be the LAN's).
fn is_virtual_adapter(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    [
        "vethernet",
        "vswitch",
        "veth",
        "virbr",
        "vbox",
        "vmnet",
        "vmenet",
        "bridge",
        "lxcbr",
        "lxdbr",
        "incusbr",
    ]
    .iter()
    .any(|p| n.starts_with(p))
        || ["hyper-v", "wsl", "docker", "virtualbox", "vmware", "default switch"]
            .iter()
            .any(|p| n.contains(p))
        || n.strip_prefix("br")
            .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit() || c == '-'))
}

fn is_vpn(name: &str) -> bool {
    ["tailscale", "wg", "zt"].iter().any(|p| name.starts_with(p))
        // Windows names adapters for people: "Tailscale", "ZeroTier One
        // [<network>]". (WireGuard's take the tunnel's own name there; its
        // address, or --advertise, has to say.)
        || ["tailscale", "zerotier"].iter().any(|p| name.to_ascii_lowercase().starts_with(p))
}

/// 100.64.0.0/10: carrier-grade NAT space, where Tailscale puts its IPs.
fn is_tailscale_range(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    a == 100 && (64..128).contains(&b)
}

/// `host[:port]` as the hub advertises it: an IP or a name (a MagicDNS name,
/// a WireGuard peer's name), with the API port when none is given. None when
/// it isn't a usable address.
pub fn advertised(raw: &str, api_port: u16) -> Option<String> {
    let s = raw.trim();
    if s.is_empty() || s.contains(['/', '?', '#', '@', ' ']) {
        return None;
    }
    if let Ok(addr) = s.parse::<SocketAddr>() {
        return (addr.port() > 0).then(|| addr.to_string());
    }
    if let Ok(ip) = s.parse::<IpAddr>() {
        return Some(SocketAddr::new(ip, api_port).to_string());
    }
    match s.rsplit_once(':') {
        Some((host, port)) => {
            let port: u16 = port.parse().ok().filter(|p| *p > 0)?;
            (!host.is_empty() && !host.contains([':', '[', ']'])).then(|| format!("{host}:{port}"))
        }
        None => (!s.contains(['[', ']'])).then(|| format!("{s}:{api_port}")),
    }
}

/// An address range (`192.168.0.0/16`, `127.0.0.1/32`, or a bare address).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cidr {
    net: IpAddr,
    prefix: u8,
}

impl Cidr {
    pub fn parse(raw: &str) -> Option<Self> {
        let raw = raw.trim();
        let (ip, prefix) = match raw.split_once('/') {
            Some((ip, p)) => (ip.parse::<IpAddr>().ok()?, p.parse::<u8>().ok()?),
            None => {
                let ip = raw.parse::<IpAddr>().ok()?;
                (ip, if ip.is_ipv4() { 32 } else { 128 })
            }
        };
        let max = if ip.is_ipv4() { 32 } else { 128 };
        (prefix <= max).then_some(Self { net: ip, prefix })
    }

    pub fn contains(&self, ip: IpAddr) -> bool {
        match (self.net, unmapped(ip)) {
            (IpAddr::V4(net), IpAddr::V4(ip)) => {
                let mask = if self.prefix == 0 { 0 } else { u32::MAX << (32 - self.prefix) };
                u32::from(net) & mask == u32::from(ip) & mask
            }
            (IpAddr::V6(net), IpAddr::V6(ip)) => {
                let mask = if self.prefix == 0 { 0 } else { u128::MAX << (128 - self.prefix) };
                u128::from(net) & mask == u128::from(ip) & mask
            }
            _ => false,
        }
    }
}

impl std::fmt::Display for Cidr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.net, self.prefix)
    }
}

/// An IPv4-mapped IPv6 address (`::ffff:192.168.1.5`) as IPv4.
fn unmapped(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(ip),
        v4 => v4,
    }
}

/// Whether a connection from `peer` comes from the home network
/// (`contracts/homes.md` §2): an IPv4 address on one of the /24s of the
/// hub's home-network addresses `lan` (VPN interfaces aren't in it), or in
/// one of the `extra` ranges (`--home-network`).
pub fn is_home(peer: IpAddr, lan: &[IpAddr], extra: &[Cidr]) -> bool {
    let peer = unmapped(peer);
    if extra.iter().any(|c| c.contains(peer)) {
        return true;
    }
    let IpAddr::V4(p) = peer else { return false };
    if p.is_loopback() || p.is_unspecified() || p.is_broadcast() {
        return false;
    }
    lan.iter().any(|ip| match ip {
        IpAddr::V4(own) => own.octets()[..3] == p.octets()[..3],
        IpAddr::V6(_) => false,
    })
}

/// Every host on the hub's /24 subnets that accepts a TCP connection on `port`.
pub async fn scan(ips: &[IpAddr], port: u16, timeout: Duration) -> Vec<Ipv4Addr> {
    let mut targets = Vec::new();
    for ip in ips {
        if let IpAddr::V4(v4) = ip {
            let [a, b, c, _] = v4.octets();
            for d in 1..=254u8 {
                let t = Ipv4Addr::new(a, b, c, d);
                if t != *v4 {
                    targets.push(t);
                }
            }
        }
    }
    let mut found = Vec::new();
    let mut pending = FuturesUnordered::new();
    let mut iter = targets.into_iter();
    // At most 128 connection attempts in flight.
    for t in iter.by_ref().take(128) {
        pending.push(probe(t, port, timeout));
    }
    while let Some(res) = pending.next().await {
        if let Some(ip) = res {
            found.push(ip);
        }
        if let Some(t) = iter.next() {
            pending.push(probe(t, port, timeout));
        }
    }
    found.sort();
    found
}

async fn probe(ip: Ipv4Addr, port: u16, timeout: Duration) -> Option<Ipv4Addr> {
    let addr = SocketAddr::new(IpAddr::V4(ip), port);
    match tokio::time::timeout(timeout, tokio::net::TcpStream::connect(addr)).await {
        Ok(Ok(_)) => Some(ip),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_virtual_interfaces() {
        assert!(is_virtual("docker0"));
        assert!(is_virtual("br-1234"));
        assert!(!is_virtual("wlp192s0"));
        assert!(!is_virtual("eth0"));
    }

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn splits_home_network_and_vpn() {
        let found = classify(
            [
                ("lo", "127.0.0.1"),
                ("wlp192s0", "192.168.1.76"),
                ("eth0", "10.0.0.5"),
                ("docker0", "172.17.0.1"),
                ("tailscale0", "100.101.102.103"),
                ("wg0", "10.8.0.2"),
                ("ztabcdef", "10.147.17.4"),
                // Tailscale in userspace or a container has no tailscale0.
                ("eth1", "100.70.1.2"),
                ("eth0", "169.254.3.3"),
                ("wlp192s0", "fe80::1"),
            ]
            .into_iter()
            .map(|(n, a)| (n.to_string(), ip(a))),
        );
        assert_eq!(found.lan, vec![ip("10.0.0.5"), ip("192.168.1.76")]);
        assert_eq!(
            found.vpn,
            vec![ip("10.8.0.2"), ip("10.147.17.4"), ip("100.70.1.2"), ip("100.101.102.103")]
        );
        assert_eq!(found.all()[0], ip("10.0.0.5"));
        assert_eq!(found.all().len(), 6);
    }

    #[test]
    fn windows_adapter_names() {
        let found = classify(
            [
                ("Wi-Fi", "192.168.1.123"),
                ("Ethernet", "169.254.242.3"),
                ("Tailscale", "100.94.0.1"),
                ("ZeroTier One [8056c2e21c000001]", "10.147.17.9"),
                ("Loopback Pseudo-Interface 1", "127.0.0.1"),
            ]
            .into_iter()
            .map(|(n, a)| (n.to_string(), ip(a))),
        );
        assert_eq!(found.lan, vec![ip("192.168.1.123")]);
        assert_eq!(found.vpn, vec![ip("10.147.17.9"), ip("100.94.0.1")]);
    }

    #[test]
    fn virtual_adapters_come_after_physical_ones() {
        // The Windows PC: WSL's switch has a lower address than the Wi-Fi.
        let found = classify(
            [
                ("vEthernet (WSL (Hyper-V firewall))", "172.31.192.1"),
                ("Bluetooth Network Connection 2", "169.254.47.86"),
                ("Wi-Fi", "192.168.1.123"),
                ("Tailscale", "100.94.240.44"),
            ]
            .into_iter()
            .map(|(n, a)| (n.to_string(), ip(a))),
        );
        assert_eq!(found.lan, vec![ip("192.168.1.123"), ip("172.31.192.1")]);
        assert_eq!(found.all(), vec![ip("192.168.1.123"), ip("172.31.192.1"), ip("100.94.240.44")]);

        // Each kind on each OS; physical ones keep their address order.
        let found = classify(
            [
                ("vEthernet (Default Switch)", "172.20.0.1"),
                ("VirtualBox Host-Only Network", "192.168.56.1"),
                ("VMware Network Adapter VMnet8", "192.168.100.1"),
                ("bridge100", "192.168.64.1"),
                ("br0", "10.0.0.2"),
                ("en0", "192.168.1.20"),
                ("Ethernet", "192.168.2.20"),
                ("enp5s0", "10.1.0.4"),
            ]
            .into_iter()
            .map(|(n, a)| (n.to_string(), ip(a))),
        );
        assert_eq!(
            found.lan,
            vec![
                ip("10.1.0.4"),
                ip("192.168.1.20"),
                ip("192.168.2.20"),
                ip("10.0.0.2"),
                ip("172.20.0.1"),
                ip("192.168.56.1"),
                ip("192.168.64.1"),
                ip("192.168.100.1"),
            ]
        );
    }

    #[test]
    fn names_of_virtual_adapters() {
        for n in [
            "vEthernet (WSL (Hyper-V firewall))",
            "vEthernet (WSL)",
            "vEthernet (Default Switch)",
            "vEthernet (DockerNAT)",
            "vEthernet (External)",
            "VirtualBox Host-Only Network",
            "VMware Network Adapter VMnet1",
            "vboxnet0",
            "vmnet8",
            "bridge100",
            "br0",
            "br-lan",
            "virbr0",
            "veth1a2b",
            "lxcbr0",
        ] {
            assert!(is_virtual_adapter(n), "{n}");
        }
        for n in [
            "Wi-Fi",
            "Ethernet",
            "Ethernet 2",
            "eth0",
            "en0",
            "wlp192s0",
            "enp5s0",
            "Broadband",
            "bond0",
        ] {
            assert!(!is_virtual_adapter(n), "{n}");
        }
    }

    #[test]
    fn an_address_on_two_adapters_is_listed_once_where_its_physical() {
        let found = classify(
            [("vEthernet (External)", "192.168.1.50"), ("Ethernet", "192.168.1.50")]
                .into_iter()
                .map(|(n, a)| (n.to_string(), ip(a))),
        );
        assert_eq!(found.lan, vec![ip("192.168.1.50")]);
    }

    #[test]
    fn home_is_the_hubs_slash_24s_or_given_ranges() {
        let lan = [ip("192.168.1.76"), ip("10.0.0.5")];
        assert!(is_home(ip("192.168.1.20"), &lan, &[]));
        assert!(is_home(ip("::ffff:192.168.1.20"), &lan, &[]), "v4-mapped");
        assert!(is_home(ip("10.0.0.200"), &lan, &[]));
        assert!(is_home(ip("192.168.1.76"), &lan, &[]), "the hub's own machine on the LAN");
        for away in [
            "192.168.2.20",
            "8.8.8.8",
            "100.101.102.103",
            "10.8.0.2",
            "127.0.0.1",
            "fe80::1",
            "::1",
        ] {
            assert!(!is_home(ip(away), &lan, &[]), "{away}");
        }
        // Wider home networks and QA (`--home-network`).
        let wide = [Cidr::parse("192.168.0.0/16").unwrap(), Cidr::parse("127.0.0.1").unwrap()];
        assert!(is_home(ip("192.168.2.20"), &lan, &wide));
        assert!(is_home(ip("127.0.0.1"), &lan, &wide));
        assert!(!is_home(ip("127.0.0.2"), &lan, &wide));
        assert!(!is_home(ip("100.101.102.103"), &[], &wide));
        assert_eq!(Cidr::parse("10.0.0.0/8").unwrap().to_string(), "10.0.0.0/8");
        assert!(Cidr::parse("fd00::/8").unwrap().contains(ip("fd12::1")));
        assert!(Cidr::parse("0.0.0.0/0").unwrap().contains(ip("8.8.8.8")));
        for bad in ["", "10.0.0.0/33", "hub.lan", "10.0.0/8", "::/129"] {
            assert_eq!(Cidr::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn tailscale_range_is_100_64_slash_10() {
        assert!(is_tailscale_range("100.64.0.1".parse().unwrap()));
        assert!(is_tailscale_range("100.127.255.254".parse().unwrap()));
        assert!(!is_tailscale_range("100.128.0.1".parse().unwrap()));
        assert!(!is_tailscale_range("100.63.0.1".parse().unwrap()));
    }

    #[test]
    fn advertised_addresses_get_the_api_port() {
        assert_eq!(advertised("100.101.102.103", 8443).as_deref(), Some("100.101.102.103:8443"));
        assert_eq!(advertised("hub.tail1234.ts.net", 8443).as_deref(), Some("hub.tail1234.ts.net:8443"));
        assert_eq!(advertised(" hub.lan:9443 ", 8443).as_deref(), Some("hub.lan:9443"));
        assert_eq!(advertised("10.8.0.2:443", 8443).as_deref(), Some("10.8.0.2:443"));
        assert_eq!(advertised("fd7a:115c:a1e0::1", 8443).as_deref(), Some("[fd7a:115c:a1e0::1]:8443"));
        assert_eq!(advertised("[fd7a::1]:9000", 8443).as_deref(), Some("[fd7a::1]:9000"));
        for bad in [
            "",
            "https://hub",
            "hub:0",
            "hub:x",
            "a b",
            "user@hub",
            ":8443",
            "[::1]",
            "10.0.0.1:0",
        ] {
            assert_eq!(advertised(bad, 8443), None, "{bad}");
        }
    }
}
