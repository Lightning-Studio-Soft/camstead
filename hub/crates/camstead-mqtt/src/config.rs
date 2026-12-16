//! Where the broker is and how to talk to it (`--mqtt-url`, `--mqtt-prefix`,
//! `--mqtt-discovery-prefix`). The password never reaches a log line: `Debug`
//! redacts it, and errors never repeat the URL.

use std::fmt;
use std::time::Duration;

pub const DEFAULT_PREFIX: &str = "camstead";
pub const DEFAULT_DISCOVERY_PREFIX: &str = "homeassistant";

#[derive(Clone)]
pub struct Config {
    pub host: String,
    pub port: u16,
    /// `mqtts://`: TLS, checked against the system's roots (Mozilla's when
    /// there are none).
    pub tls: bool,
    pub username: Option<String>,
    pub password: Option<String>,
    /// State and command topics (`<prefix>/mode`, `<prefix>/camera/…`).
    pub prefix: String,
    /// Home Assistant's discovery prefix.
    pub discovery_prefix: String,
    /// Waits between connection attempts double from `retry_min` to `retry_max`.
    pub retry_min: Duration,
    pub retry_max: Duration,
    /// How long a siren switched on from MQTT sounds (the app's 10 s).
    pub siren_seconds: u32,
    /// How often floodlights are read back: a change from the app arrives
    /// no other way.
    pub light_poll: Duration,
    /// How often the bridge reads everything again, in case it missed an update.
    pub resync: Duration,
}

impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("tls", &self.tls)
            .field("username", &self.username)
            .field("password", &self.password.as_ref().map(|_| "<redacted>"))
            .field("prefix", &self.prefix)
            .field("discovery_prefix", &self.discovery_prefix)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    /// Never repeats the URL: it may hold the password.
    #[error("the MQTT URL must look like mqtt://[user:pass@]host[:port] (mqtts:// for TLS)")]
    Url,
    #[error("the {0} may hold letters, digits, '-', '_' and inner '/', and no '+', '#' or spaces")]
    Prefix(&'static str),
    #[error("the MQTT prefix and the discovery prefix must differ")]
    SamePrefixes,
    #[error("TLS for MQTT: {0}")]
    Tls(String),
}

impl Config {
    /// `url`: `mqtt://[user:pass@]host[:port]` (1883) or `mqtts://…` (8883).
    /// Prefixes default to `camstead` and `homeassistant`.
    pub fn parse(url: &str, prefix: Option<&str>, discovery_prefix: Option<&str>) -> Result<Self, ConfigError> {
        let url = url::Url::parse(url.trim()).map_err(|_| ConfigError::Url)?;
        let (tls, default_port) = match url.scheme() {
            "mqtt" | "tcp" => (false, 1883),
            "mqtts" | "ssl" => (true, 8883),
            _ => return Err(ConfigError::Url),
        };
        let host = match url.host() {
            Some(url::Host::Domain(d)) if !d.is_empty() => d.to_string(),
            Some(url::Host::Ipv4(a)) => a.to_string(),
            Some(url::Host::Ipv6(a)) => a.to_string(),
            _ => return Err(ConfigError::Url),
        };
        if !matches!(url.path(), "" | "/") || url.query().is_some() || url.fragment().is_some() {
            return Err(ConfigError::Url);
        }
        let username = Some(percent_decode(url.username())?).filter(|u| !u.is_empty());
        let password = url.password().map(percent_decode).transpose()?.filter(|p| !p.is_empty());
        let prefix = topic_prefix(prefix.unwrap_or(DEFAULT_PREFIX), "MQTT prefix")?;
        let discovery_prefix = topic_prefix(discovery_prefix.unwrap_or(DEFAULT_DISCOVERY_PREFIX), "MQTT discovery prefix")?;
        // `<prefix>/status` is the hub's, `<discovery>/status` Home Assistant's.
        if prefix == discovery_prefix {
            return Err(ConfigError::SamePrefixes);
        }
        Ok(Self {
            host,
            port: url.port().unwrap_or(default_port),
            tls,
            username,
            password,
            prefix,
            discovery_prefix,
            retry_min: Duration::from_secs(1),
            retry_max: Duration::from_secs(60),
            siren_seconds: 10,
            light_poll: Duration::from_secs(120),
            resync: Duration::from_secs(60),
        })
    }

    /// A password given on its own (`--mqtt-password`, the add-on's masked
    /// option) wins over one in the URL.
    pub fn with_password(mut self, password: Option<String>) -> Self {
        if let Some(p) = password.filter(|p| !p.is_empty()) {
            self.password = Some(p);
        }
        self
    }

    /// `host:port` for log lines (never the credentials).
    pub fn broker(&self) -> String {
        let scheme = if self.tls { "mqtts" } else { "mqtt" };
        if self.host.contains(':') {
            format!("{scheme}://[{}]:{}", self.host, self.port)
        } else {
            format!("{scheme}://{}:{}", self.host, self.port)
        }
    }
}

fn topic_prefix(p: &str, what: &'static str) -> Result<String, ConfigError> {
    let p = p.trim();
    let ok = !p.is_empty()
        && !p.starts_with('/')
        && !p.ends_with('/')
        && !p.contains("//")
        && p.len() <= 64
        && p.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '/'));
    if ok { Ok(p.to_string()) } else { Err(ConfigError::Prefix(what)) }
}

/// `%40` → `@` in the URL's user and password.
fn percent_decode(s: &str) -> Result<String, ConfigError> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = bytes.get(i + 1..i + 3).ok_or(ConfigError::Url)?;
            let hex = std::str::from_utf8(hex).map_err(|_| ConfigError::Url)?;
            out.push(u8::from_str_radix(hex, 16).map_err(|_| ConfigError::Url)?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| ConfigError::Url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_plain_and_tls_urls() {
        let c = Config::parse("mqtt://core-mosquitto", None, None).unwrap();
        assert_eq!((c.host.as_str(), c.port, c.tls), ("core-mosquitto", 1883, false));
        assert_eq!((c.username, c.password), (None, None));
        assert_eq!((c.prefix.as_str(), c.discovery_prefix.as_str()), ("camstead", "homeassistant"));

        let c = Config::parse(
            " mqtts://hub:p%40ss%2Fw0rd@broker.example.net:8884/ ",
            Some("home/cams"),
            Some("ha"),
        )
        .unwrap();
        assert_eq!((c.host.as_str(), c.port, c.tls), ("broker.example.net", 8884, true));
        assert_eq!(c.username.as_deref(), Some("hub"));
        assert_eq!(c.password.as_deref(), Some("p@ss/w0rd"));
        assert_eq!((c.prefix.as_str(), c.discovery_prefix.as_str()), ("home/cams", "ha"));
        assert_eq!(c.broker(), "mqtts://broker.example.net:8884");

        let c = Config::parse("mqtts://[fd00::5]", None, None).unwrap();
        assert_eq!((c.host.as_str(), c.port), ("fd00::5", 8883));
        assert_eq!(c.broker(), "mqtts://[fd00::5]:8883");
    }

    #[test]
    fn a_separate_password_wins() {
        let c = Config::parse("mqtt://hub:old@10.0.0.2", None, None).unwrap();
        assert_eq!(c.clone().with_password(Some("new".into())).password.as_deref(), Some("new"));
        assert_eq!(c.clone().with_password(Some(String::new())).password.as_deref(), Some("old"));
        assert_eq!(c.with_password(None).password.as_deref(), Some("old"));
    }

    #[test]
    fn rejects_other_urls_without_repeating_them() {
        for url in [
            "",
            "core-mosquitto:1883",
            "http://broker",
            "mqtt://",
            "mqtt://broker/camstead",
            "mqtt://broker?client_id=x",
            "mqtt://user:bad%zzsecret@broker",
        ] {
            let err = Config::parse(url, None, None).unwrap_err();
            assert_eq!(err, ConfigError::Url, "{url}");
            assert!(!err.to_string().contains("secret"));
        }
    }

    #[test]
    fn rejects_prefixes_that_break_topics() {
        for p in ["", "/camstead", "camstead/", "cam//stead", "cam+", "cam/#", "cam stead"] {
            assert!(
                matches!(Config::parse("mqtt://b", Some(p), None), Err(ConfigError::Prefix(_))),
                "{p:?}"
            );
            assert!(
                matches!(Config::parse("mqtt://b", None, Some(p)), Err(ConfigError::Prefix(_))),
                "{p:?}"
            );
        }
        assert_eq!(
            Config::parse("mqtt://b", Some("homeassistant"), None).unwrap_err(),
            ConfigError::SamePrefixes
        );
    }

    #[test]
    fn debug_never_shows_the_password() {
        let c = Config::parse("mqtt://hub:s3cret-pass@broker", None, None).unwrap();
        let shown = format!("{c:?}");
        assert!(!shown.contains("s3cret-pass"), "{shown}");
        assert!(shown.contains("<redacted>"));
    }
}
