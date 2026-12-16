//! The hub's look around the home network for cameras its drivers don't
//! find themselves (ADR 0052): makers' discovery probes (SADP, DHIP), RTSP
//! ports across each /24 the hub is on, then for each device found its
//! other ports, its web server's name and its MAC. Nothing logs in.
//!
//! WS-Discovery is the ONVIF driver's; its finds come in as `known` hosts.

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4};
use std::time::{Duration, Instant};

use futures::StreamExt;
use futures::stream::FuturesUnordered;
use tokio::net::UdpSocket;
use tracing::debug;

use crate::fingerprint::Fingerprint;
use crate::{dhip, http, neighbours, sadp};

/// What the scan does; [`Options::default`] is the hub's.
#[derive(Debug, Clone)]
pub struct Options {
    /// Ports tried on every address of the hub's /24s: RTSP's, and the
    /// ones cameras serve RTSP on instead (Tuya, Aqara, GeoVision: 8554;
    /// Foscam: 88).
    pub sweep: Vec<u16>,
    /// Ports tried on each device found, for its fingerprint.
    pub check: Vec<u16>,
    /// Web ports asked for a `Server:` name, the first open one.
    pub http: Vec<u16>,
    /// How long a connection may take.
    pub connect: Duration,
    /// How long to wait for discovery replies.
    pub listen: Duration,
    /// Where SADP probes go (its group and the broadcast address), and the
    /// address its socket takes (`0.0.0.0:37020`: devices answer to the
    /// group's port).
    pub sadp_to: Vec<SocketAddr>,
    pub sadp_bind: SocketAddr,
    /// DHIP's port; probes go to the broadcast address and to each device.
    pub dhip_port: u16,
    pub dhip_broadcast: bool,
    /// Read the neighbour table for MACs.
    pub neighbours: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            sweep: vec![554, 8554, 88],
            check: vec![
                80, 88, 443, 554, 558, 2020, 7070, 7441, 7447, 8000, 8554, 8800, 8899, 10554, 34567, 37777, 6668, 54324, 322,
            ],
            http: vec![80, 88, 8080],
            connect: Duration::from_millis(600),
            listen: Duration::from_millis(1500),
            sadp_to: vec![
                SocketAddr::V4(SocketAddrV4::new(sadp::GROUP, sadp::PORT)),
                SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::BROADCAST, sadp::PORT)),
            ],
            sadp_bind: SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, sadp::PORT)),
            dhip_port: dhip::PORT,
            dhip_broadcast: true,
            neighbours: true,
        }
    }
}

/// Every device that answered something, with what it said. `lan` is the
/// hub's own LAN addresses (their /24s are searched); `known` are hosts
/// other drivers found, with the words ONVIF discovery read from them.
pub async fn scan(lan: &[IpAddr], known: &[(String, Vec<String>)], opts: &Options) -> Vec<Fingerprint> {
    let started = Instant::now();
    let own: Vec<Ipv4Addr> = lan
        .iter()
        .filter_map(|ip| match ip {
            IpAddr::V4(v4) => Some(*v4),
            IpAddr::V6(_) => None,
        })
        .collect();
    let targets = targets(&own);
    let (sadp, dhip, swept) = tokio::join!(
        sadp_search(&own, opts),
        dhip_search(&[], opts, opts.dhip_broadcast),
        sweep(&targets, &opts.sweep, opts.connect)
    );
    let mut found: BTreeMap<Ipv4Addr, Fingerprint> = BTreeMap::new();
    for (ip, port) in swept {
        entry(&mut found, ip).open.push(port);
    }
    for (from, reply) in sadp {
        // The device's own address, when it says (replies come by multicast).
        let ip = reply.ip.as_deref().and_then(|a| a.parse().ok()).unwrap_or(from);
        let f = entry(&mut found, ip);
        f.mac = f.mac.take().or_else(|| reply.mac.clone());
        f.sadp = Some(reply);
    }
    for (from, reply) in dhip {
        let ip = reply.ip.as_deref().and_then(|a| a.parse().ok()).unwrap_or(from);
        let f = entry(&mut found, ip);
        f.mac = f.mac.take().or_else(|| reply.mac.clone());
        f.dhip = Some(reply);
    }
    for (host, words) in known {
        if let Ok(ip) = host.parse::<Ipv4Addr>() {
            let f = entry(&mut found, ip);
            for w in words {
                if !f.onvif.contains(w) {
                    f.onvif.push(w.clone());
                }
            }
        }
    }
    // Each device: its other ports and web server, and DHIP asked directly
    // (Dahua answers a unicast probe where a broadcast doesn't get through).
    let ask: Vec<Ipv4Addr> = found.iter().filter(|(_, f)| f.dhip.is_none()).map(|(ip, _)| *ip).collect();
    let checks = futures::stream::iter(found.keys().copied().collect::<Vec<_>>())
        .map(|ip| async move {
            let open = open_ports(ip, &opts.check, opts.connect).await;
            let mut banner = None;
            for port in opts.http.iter().filter(|p| open.contains(p)) {
                banner = http::fetch(IpAddr::V4(ip), *port, opts.connect * 3).await;
                if banner.is_some() {
                    break;
                }
            }
            (ip, open, banner)
        })
        .buffer_unordered(32)
        .collect::<Vec<_>>();
    let (checked, dhip_direct) = tokio::join!(checks, dhip_search(&ask, opts, false));
    for (ip, open, banner) in checked {
        let f = entry(&mut found, ip);
        for p in open {
            if !f.open.contains(&p) {
                f.open.push(p);
            }
        }
        f.open.sort_unstable();
        f.http = banner;
    }
    for (from, reply) in dhip_direct {
        let f = entry(&mut found, from);
        f.mac = f.mac.take().or_else(|| reply.mac.clone());
        f.dhip = Some(reply);
    }
    if opts.neighbours {
        let table = neighbours::table();
        for (ip, f) in &mut found {
            if let Some(mac) = table.get(ip) {
                f.mac = Some(mac.clone());
            }
        }
    }
    let out: Vec<Fingerprint> = found.into_values().collect();
    debug!(devices = out.len(), ms = started.elapsed().as_millis() as u64, "brand fingerprints");
    out
}

fn entry(found: &mut BTreeMap<Ipv4Addr, Fingerprint>, ip: Ipv4Addr) -> &mut Fingerprint {
    found.entry(ip).or_insert_with(|| Fingerprint {
        host: ip.to_string(),
        ..Default::default()
    })
}

/// Every other address of the hub's /24s.
fn targets(own: &[Ipv4Addr]) -> Vec<Ipv4Addr> {
    let mut out = Vec::new();
    for v4 in own {
        let [a, b, c, _] = v4.octets();
        for d in 1..=254u8 {
            let t = Ipv4Addr::new(a, b, c, d);
            if !own.contains(&t) && !out.contains(&t) {
                out.push(t);
            }
        }
    }
    out
}

/// Which of `ports` take a connection on each of `targets` (at most 192
/// attempts at a time).
async fn sweep(targets: &[Ipv4Addr], ports: &[u16], timeout: Duration) -> Vec<(Ipv4Addr, u16)> {
    // Owned pairs: a borrowing iterator in the stream makes its future not
    // general enough to be Send behind an axum handler.
    let pairs: Vec<(Ipv4Addr, u16)> = targets.iter().flat_map(|ip| ports.iter().map(|p| (*ip, *p))).collect();
    futures::stream::iter(pairs)
        .map(|(ip, port)| async move { connects(ip, port, timeout).await.then_some((ip, port)) })
        .buffer_unordered(192)
        .filter_map(|x| async move { x })
        .collect()
        .await
}

async fn open_ports(ip: Ipv4Addr, ports: &[u16], timeout: Duration) -> Vec<u16> {
    let mut tries: FuturesUnordered<_> = ports
        .iter()
        .map(|p| async move { connects(ip, *p, timeout).await.then_some(*p) })
        .collect();
    let mut open = Vec::new();
    while let Some(r) = tries.next().await {
        open.extend(r);
    }
    open
}

async fn connects(ip: Ipv4Addr, port: u16, timeout: Duration) -> bool {
    matches!(
        tokio::time::timeout(timeout, tokio::net::TcpStream::connect(SocketAddr::new(IpAddr::V4(ip), port))).await,
        Ok(Ok(_))
    )
}

/// One SADP inquiry; the replies until `listen` runs out.
async fn sadp_search(own: &[Ipv4Addr], opts: &Options) -> Vec<(Ipv4Addr, sadp::SadpReply)> {
    let Some(sock) = sadp_socket(opts.sadp_bind, own) else {
        return Vec::new();
    };
    let uuid = probe_uuid();
    let probe = sadp::probe(&uuid);
    for to in &opts.sadp_to {
        let _ = sock.send_to(probe.as_bytes(), to).await;
    }
    collect(&sock, opts.listen, sadp::parse).await
}

/// A socket on SADP's port shared with anything else on it (another hub,
/// Hikvision's own tool), in the group on each LAN interface; else any
/// port, which hears only devices that answer the sender.
fn sadp_socket(bind: SocketAddr, own: &[Ipv4Addr]) -> Option<UdpSocket> {
    use socket2::{Domain, Protocol, Socket, Type};
    let shared = || -> std::io::Result<std::net::UdpSocket> {
        let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
        s.set_reuse_address(true)?;
        s.set_broadcast(true)?;
        s.set_multicast_ttl_v4(1)?;
        s.bind(&bind.into())?;
        if bind.ip().is_unspecified() {
            for iface in own {
                let _ = s.join_multicast_v4(&sadp::GROUP, iface);
            }
        }
        s.set_nonblocking(true)?;
        Ok(s.into())
    };
    let std_sock = shared()
        .or_else(|e| {
            debug!(error = %e, "SADP's port is taken; listening on another");
            let s = camstead_udp::bind_std(SocketAddr::new(bind.ip(), 0))?;
            s.set_broadcast(true)?;
            s.set_nonblocking(true)?;
            Ok::<_, std::io::Error>(s)
        })
        .ok()?;
    camstead_udp::from_std(std_sock).ok()
}

/// DHIP's search, to the broadcast address and/or to each of `to`.
async fn dhip_search(to: &[Ipv4Addr], opts: &Options, broadcast: bool) -> Vec<(Ipv4Addr, dhip::DhipReply)> {
    if to.is_empty() && !broadcast {
        return Vec::new();
    }
    let Ok(sock) = camstead_udp::bind((Ipv4Addr::UNSPECIFIED, 0)).await else {
        return Vec::new();
    };
    let _ = sock.set_broadcast(true);
    let probe = dhip::probe();
    if broadcast {
        let _ = sock.send_to(&probe, (Ipv4Addr::BROADCAST, opts.dhip_port)).await;
    }
    for ip in to {
        let _ = sock.send_to(&probe, (*ip, opts.dhip_port)).await;
    }
    let wait = if broadcast {
        opts.listen
    } else {
        opts.listen.min(Duration::from_millis(900))
    };
    collect(&sock, wait, dhip::parse).await
}

/// Replies `parse` understands, from IPv4 senders, until `wait` runs out.
async fn collect<T>(sock: &UdpSocket, wait: Duration, parse: impl Fn(&[u8]) -> Option<T>) -> Vec<(Ipv4Addr, T)> {
    let deadline = tokio::time::Instant::now() + wait;
    let mut buf = vec![0u8; 8192];
    let mut out = Vec::new();
    loop {
        let Ok(Ok((n, from))) = tokio::time::timeout_at(deadline, sock.recv_from(&mut buf)).await else {
            break;
        };
        if let (SocketAddr::V4(from), Some(reply)) = (from, parse(&buf[..n])) {
            out.push((*from.ip(), reply));
        }
    }
    out
}

/// A UUID-shaped id for one SADP search (devices echo it; it needs no
/// randomness of quality).
fn probe_uuid() -> String {
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let h = format!("{:032X}", n ^ 0x5ADB_0000_0000_0000_0000_0000_C0FF_EE00);
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fake device on loopback: answers SADP and DHIP probes like the
    /// recorded replies, and serves a web page with a `Server:` name.
    struct FakeDevice {
        udp: SocketAddr,
        http: u16,
        rtsp: u16,
    }

    async fn fake_device(sadp_reply: Option<&'static str>, dhip_reply: Option<Vec<u8>>) -> FakeDevice {
        let udp = camstead_udp::bind("127.0.0.1:0").await.unwrap();
        let addr = udp.local_addr().unwrap();
        tokio::spawn(async move {
            let mut buf = [0u8; 2048];
            while let Ok((n, from)) = udp.recv_from(&mut buf).await {
                let got = &buf[..n];
                if got.starts_with(b"<?xml")
                    && let Some(r) = sadp_reply
                {
                    let _ = udp.send_to(r.as_bytes(), from).await;
                }
                if got.get(4..8) == Some(b"DHIP")
                    && let Some(r) = &dhip_reply
                {
                    let _ = udp.send_to(r, from).await;
                }
            }
        });
        let web = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let http = web.local_addr().unwrap().port();
        tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            while let Ok((mut s, _)) = web.accept().await {
                let mut b = [0u8; 512];
                let _ = s.read(&mut b).await;
                let _ = s.write_all(b"HTTP/1.1 401 Unauthorized\r\nServer: uc-httpd 1.0.0\r\n\r\n").await;
            }
        });
        let rtsp_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let rtsp = rtsp_listener.local_addr().unwrap().port();
        tokio::spawn(async move { while rtsp_listener.accept().await.is_ok() {} });
        FakeDevice { udp: addr, http, rtsp }
    }

    fn local(dev: &FakeDevice) -> Options {
        Options {
            sweep: vec![],
            check: vec![dev.http, dev.rtsp, 9],
            http: vec![dev.http],
            connect: Duration::from_millis(300),
            listen: Duration::from_millis(400),
            sadp_to: vec![dev.udp],
            sadp_bind: "127.0.0.1:0".parse().unwrap(),
            dhip_port: dev.udp.port(),
            dhip_broadcast: false,
            neighbours: false,
        }
    }

    #[tokio::test]
    async fn sadp_finds_a_camera_waiting_for_its_password() {
        let dev = fake_device(Some(crate::sadp::tests::CAMERA), None).await;
        let found = scan(&[], &[], &local(&dev)).await;
        // The reply names its own address, so it's filed under that.
        let f = found.iter().find(|f| f.host == "192.0.2.64").expect("the SADP device");
        let s = f.sadp.as_ref().unwrap();
        assert_eq!(s.activated, Some(false));
        assert_eq!(f.mac.as_deref(), Some("c0:56:e3:00:00:01"));
        let suggested = crate::suggest(crate::catalog(), f).unwrap();
        assert_eq!(suggested.preset.id, "hikvision");
    }

    #[tokio::test]
    async fn a_known_host_gets_its_ports_web_server_and_dhip() {
        let reply = crate::dhip::tests::reply("IPC", "IPC-HFW2431S-S-S2", "Dahua", 0);
        let dev = fake_device(None, Some(reply)).await;
        let known = vec![("127.0.0.1".to_string(), vec!["General".to_string()])];
        let found = scan(&[], &known, &local(&dev)).await;
        let f = found.iter().find(|f| f.host == "127.0.0.1").expect("the known host");
        assert_eq!(f.open, {
            let mut v = vec![dev.http, dev.rtsp];
            v.sort_unstable();
            v
        });
        assert_eq!(f.http.as_deref(), Some("uc-httpd 1.0.0"));
        assert_eq!(f.onvif, vec!["General".to_string()]);
        assert_eq!(f.dhip.as_ref().and_then(|d| d.model.as_deref()), Some("IPC-HFW2431S-S-S2"));
        assert_eq!(
            crate::suggest(crate::catalog(), f).unwrap().preset.id,
            "dahua",
            "DHIP beats the web server"
        );
    }

    #[test]
    fn the_hubs_slash_24s_without_itself() {
        let t = targets(&["192.168.1.76".parse().unwrap()]);
        assert_eq!(t.len(), 253);
        assert!(!t.contains(&"192.168.1.76".parse().unwrap()));
        assert_eq!(probe_uuid().len(), 36);
    }
}
