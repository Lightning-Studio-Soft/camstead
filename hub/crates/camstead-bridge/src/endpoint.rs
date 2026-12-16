//! A server's address as the owner typed it, and which scheme and port to
//! try. HTTPS is tried first; plain HTTP only for a server on the home
//! network (a private address, `.local`, `.lan`, `.home.arpa`, a name
//! without a dot), so a token or password never crosses the internet in
//! the clear. Each candidate is checked without a login first
//! ([`pick`]), and the login goes only to the one that answered.

use std::future::Future;
use std::net::IpAddr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scheme {
    Http,
    Https,
}

impl Scheme {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Https => "https",
        }
    }
}

/// What the owner typed: `host`, `host:port`, `[v6]:port`, with or without
/// `http://` or `https://` and a trailing `/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Typed {
    pub scheme: Option<Scheme>,
    pub host: String,
    pub port: Option<u16>,
}

impl Typed {
    pub fn parse(raw: &str) -> Result<Self, String> {
        let mut rest = raw.trim();
        let mut scheme = None;
        for (prefix, s) in [("https://", Scheme::Https), ("http://", Scheme::Http)] {
            if rest.len() >= prefix.len() && rest[..prefix.len()].eq_ignore_ascii_case(prefix) {
                rest = &rest[prefix.len()..];
                scheme = Some(s);
            }
        }
        let rest = rest.trim_end_matches('/');
        if rest.is_empty() || rest.contains(['/', ' ', '@', '?', '#']) {
            return Err("type the server's address: a name or IP address, and its port if it isn't the usual one".into());
        }
        let (host, port) = if let Some(v6) = rest.strip_prefix('[') {
            let (h, after) = v6.split_once(']').ok_or("an IPv6 address goes in brackets")?;
            let port = match after.strip_prefix(':') {
                Some(p) => Some(p.parse::<u16>().map_err(|_| "the port must be a number")?),
                None if after.is_empty() => None,
                None => return Err("an IPv6 address goes in brackets".into()),
            };
            (h.to_string(), port)
        } else {
            match rest.rsplit_once(':') {
                // A bare IPv6 address has several colons and no port.
                Some((h, _)) if h.contains(':') => (rest.to_string(), None),
                Some((h, p)) => (h.to_string(), Some(p.parse::<u16>().map_err(|_| "the port must be a number")?)),
                None => (rest.to_string(), None),
            }
        };
        if host.is_empty() || port == Some(0) {
            return Err("type the server's address".into());
        }
        Ok(Self {
            scheme,
            host: host.to_ascii_lowercase(),
            port,
        })
    }

    /// Whether the server is on the home network, by its address.
    pub fn at_home(&self) -> bool {
        at_home(&self.host)
    }
}

/// A server's address, decided.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Endpoint {
    pub scheme: Scheme,
    pub host: String,
    pub port: u16,
}

impl Endpoint {
    pub fn new(scheme: Scheme, host: &str, port: u16) -> Self {
        Self {
            scheme,
            host: host.to_ascii_lowercase(),
            port,
        }
    }

    /// The host as it goes in a URL (an IPv6 address in brackets).
    pub fn url_host(&self) -> String {
        url_host(&self.host)
    }

    fn default_port(&self) -> bool {
        matches!((self.scheme, self.port), (Scheme::Https, 443) | (Scheme::Http, 80))
    }

    /// `https://host[:port]`.
    pub fn base(&self) -> String {
        if self.default_port() {
            format!("{}://{}", self.scheme.as_str(), self.url_host())
        } else {
            format!("{}://{}:{}", self.scheme.as_str(), self.url_host(), self.port)
        }
    }

    /// `wss://host[:port]` (or `ws://`).
    pub fn ws_base(&self) -> String {
        let ws = match self.scheme {
            Scheme::Https => "wss",
            Scheme::Http => "ws",
        };
        if self.default_port() {
            format!("{ws}://{}", self.url_host())
        } else {
            format!("{ws}://{}:{}", self.url_host(), self.port)
        }
    }

    /// The camera's host as the hub keeps it (no scheme: the hub refuses a
    /// `/` there): `host:port`, so two servers on one machine stay apart.
    pub fn keep(&self) -> String {
        format!("{}:{}", self.url_host(), self.port)
    }

    pub fn tls(&self) -> bool {
        self.scheme == Scheme::Https
    }
}

/// `host` as it goes in a URL.
pub fn url_host(host: &str) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_string()
    }
}

/// A brand's usual ports: what to try when the owner typed none, in order
/// (HTTPS first), and which port means which scheme.
#[derive(Debug, Clone, Copy)]
pub struct Ports {
    pub http: u16,
    pub https: u16,
    /// Tried in this order when no port was typed.
    pub untyped: &'static [(Scheme, u16)],
}

/// The endpoints to try for what was typed, in order. Plain HTTP only
/// for a server on the home network; an `http://` typed for one that
/// isn't is an error.
pub fn candidates(typed: &Typed, ports: &Ports) -> Result<Vec<Endpoint>, String> {
    let home = typed.at_home();
    let ep = |s, p| Endpoint::new(s, &typed.host, p);
    let all: Vec<Endpoint> = match (typed.scheme, typed.port) {
        (Some(Scheme::Http), _) if !home => {
            return Err("use https:// for a server outside the home network".into());
        }
        (Some(s), Some(p)) => vec![ep(s, p)],
        (Some(Scheme::Https), None) => vec![
            ep(Scheme::Https, if ports.https == 443 { 443 } else { ports.https }),
            ep(Scheme::Https, 443),
        ],
        (Some(Scheme::Http), None) => vec![ep(Scheme::Http, ports.http), ep(Scheme::Http, 80)],
        (None, Some(p)) if p == ports.https || p == 443 => vec![ep(Scheme::Https, p)],
        (None, Some(p)) if p == ports.http || p == 80 => vec![ep(Scheme::Https, p), ep(Scheme::Http, p)],
        (None, Some(p)) => vec![ep(Scheme::Https, p), ep(Scheme::Http, p)],
        (None, None) => ports.untyped.iter().map(|(s, p)| ep(*s, *p)).collect(),
    };
    let mut out: Vec<Endpoint> = Vec::new();
    for e in all {
        if (e.scheme == Scheme::Https || home) && !out.contains(&e) {
            out.push(e);
        }
    }
    if out.is_empty() {
        return Err("use https:// for a server outside the home network".into());
    }
    Ok(out)
}

/// The first candidate `probe` reaches (it sends no login), else the
/// first failure's reason.
pub async fn pick<F, Fut>(candidates: Vec<Endpoint>, probe: F) -> Result<Endpoint, String>
where
    F: Fn(Endpoint) -> Fut,
    Fut: Future<Output = Result<(), String>>,
{
    let mut first_error = None;
    for ep in candidates {
        match probe(ep.clone()).await {
            Ok(()) => return Ok(ep),
            Err(e) => {
                tracing::debug!(server = %ep.base(), "not there: {e}");
                first_error.get_or_insert(e);
            }
        }
    }
    Err(first_error.unwrap_or_else(|| "nothing answers there".into()))
}

/// Whether `host` is on the home network: a private, loopback, link-local
/// or unique-local address, or a name only the home network resolves.
pub fn at_home(host: &str) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = host.parse::<IpAddr>() {
        return match ip {
            IpAddr::V4(v4) => v4.is_private() || v4.is_loopback() || v4.is_link_local(),
            IpAddr::V6(v6) => v6.is_loopback() || (v6.segments()[0] & 0xfe00) == 0xfc00 || (v6.segments()[0] & 0xffc0) == 0xfe80,
        };
    }
    let name = host.trim_end_matches('.').to_ascii_lowercase();
    !name.contains('.')
        || [".local", ".lan", ".home.arpa", ".internal", ".home", ".localdomain"]
            .iter()
            .any(|s| name.ends_with(s))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HA: Ports = Ports {
        http: 8123,
        https: 8123,
        untyped: &[(Scheme::Https, 8123), (Scheme::Http, 8123), (Scheme::Https, 443)],
    };

    fn tries(raw: &str, ports: &Ports) -> Vec<String> {
        candidates(&Typed::parse(raw).unwrap(), ports)
            .unwrap()
            .iter()
            .map(Endpoint::base)
            .collect()
    }

    #[test]
    fn addresses_as_typed() {
        let t = Typed::parse(" HTTPS://Home.Example.com:8443/ ").unwrap();
        assert_eq!(
            (t.scheme, t.host.as_str(), t.port),
            (Some(Scheme::Https), "home.example.com", Some(8443))
        );
        let t = Typed::parse("[fd00::5]:8123").unwrap();
        assert_eq!((t.host.as_str(), t.port), ("fd00::5", Some(8123)));
        let t = Typed::parse("fd00::5").unwrap();
        assert_eq!((t.host.as_str(), t.port), ("fd00::5", None));
        assert!(Typed::parse("http://user:pw@host").is_err());
        assert!(Typed::parse("host/path").is_err());
        assert!(Typed::parse("host:port").is_err());
        assert!(Typed::parse("").is_err());
        assert_eq!(Endpoint::new(Scheme::Https, "fd00::5", 8123).keep(), "[fd00::5]:8123");
        assert_eq!(Endpoint::new(Scheme::Https, "a.b", 443).base(), "https://a.b");
        assert_eq!(Endpoint::new(Scheme::Http, "10.0.0.2", 8123).ws_base(), "ws://10.0.0.2:8123");
    }

    #[test]
    fn https_first_and_http_only_at_home() {
        assert_eq!(
            tries("192.168.1.10", &HA),
            ["https://192.168.1.10:8123", "http://192.168.1.10:8123", "https://192.168.1.10"]
        );
        assert_eq!(
            tries("abcdef.ui.nabu.casa", &HA),
            ["https://abcdef.ui.nabu.casa:8123", "https://abcdef.ui.nabu.casa"]
        );
        assert_eq!(tries("homeassistant.local:8123", &HA), ["https://homeassistant.local:8123"]);
        assert_eq!(tries("http://10.0.0.2", &HA), ["http://10.0.0.2:8123", "http://10.0.0.2"]);
        assert_eq!(tries("ha.example.com:9000", &HA), ["https://ha.example.com:9000"]);
        let public = Typed::parse("http://ha.example.com").unwrap();
        assert!(candidates(&public, &HA).is_err());
        let nas = Ports {
            http: 5000,
            https: 5001,
            untyped: &[(Scheme::Https, 5001), (Scheme::Http, 5000)],
        };
        assert_eq!(tries("nas:5000", &nas), ["https://nas:5000", "http://nas:5000"]);
        assert_eq!(tries("10.1.1.1:5001", &nas), ["https://10.1.1.1:5001"]);
    }

    #[test]
    fn home_addresses() {
        for h in [
            "192.168.1.2",
            "10.0.0.1",
            "172.16.4.4",
            "127.0.0.1",
            "169.254.1.1",
            "fd00::1",
            "fe80::1",
            "nas",
            "ha.local",
            "x.home.arpa",
        ] {
            assert!(at_home(h), "{h}");
        }
        for h in ["8.8.8.8", "2001:db8::1", "abc.ui.nabu.casa", "example.com", "100.64.0.1"] {
            assert!(!at_home(h), "{h}");
        }
    }

    #[tokio::test]
    async fn the_first_that_answers() {
        let c = candidates(&Typed::parse("10.0.0.9").unwrap(), &HA).unwrap();
        let got = pick(c.clone(), |ep| async move {
            if ep.scheme == Scheme::Http { Ok(()) } else { Err("no TLS".into()) }
        })
        .await
        .unwrap();
        assert_eq!(got.base(), "http://10.0.0.9:8123");
        let none = pick(c, |_| async { Err::<(), String>("refused".into()) }).await;
        assert_eq!(none, Err("refused".into()));
    }
}
