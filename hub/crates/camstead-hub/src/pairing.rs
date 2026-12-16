//! Pairing codes, device tokens and the `camstead://pair` link.

use aws_lc_rs::rand::{SecureRandom, SystemRandom};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, Duration, Utc};
use sha2::{Digest, Sha256};

pub const CODE_TTL: Duration = Duration::minutes(10);

/// 32 random bytes, base64url (43 chars). Used for device tokens and pairing codes.
pub fn random_secret() -> String {
    let mut bytes = [0u8; 32];
    SystemRandom::new().fill(&mut bytes).expect("system RNG failed");
    URL_SAFE_NO_PAD.encode(bytes)
}

/// What we store instead of a secret.
pub fn hash_secret(secret: &str) -> String {
    hex::encode(Sha256::digest(secret.as_bytes()))
}

pub struct PairLink<'a> {
    pub hub_id: &'a str,
    pub hub_name: &'a str,
    /// `host:port` on the home network.
    pub lan: &'a [String],
    /// `host:port` on the owner's VPN (`x=`, left out when empty).
    pub vpn: &'a [String],
    pub fingerprint: &'a str,
    pub code: &'a str,
    /// The hub's Ed25519 identity key (`k=`), to check its answers when
    /// pairing through the rendezvous.
    pub public_key: &'a str,
    /// The helper (`r=`), only while away access is on.
    pub helper: Option<&'a str>,
}

impl PairLink<'_> {
    pub fn uri(&self) -> String {
        let name: String = url::form_urlencoded::byte_serialize(self.hub_name.as_bytes()).collect();
        let list = |addrs: &[String]| addrs.iter().map(|a| escape_address(a)).collect::<Vec<_>>().join(",");
        let vpn = if self.vpn.is_empty() {
            String::new()
        } else {
            format!("&x={}", list(self.vpn))
        };
        let helper = self
            .helper
            .map(|h| format!("&r={}", url::form_urlencoded::byte_serialize(h.as_bytes()).collect::<String>()))
            .unwrap_or_default();
        format!(
            "camstead://pair?v=1&h={}&n={name}&a={}{vpn}&fp={}&c={}&k={}{helper}",
            self.hub_id,
            list(self.lan),
            self.fingerprint,
            self.code,
            self.public_key,
        )
    }
}

/// Keeps `host:port` readable; percent-encodes anything else (IPv6 brackets).
fn escape_address(a: &str) -> String {
    a.chars()
        .map(|c| match c {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '.' | '-' | ':' => c.to_string(),
            _ => c.to_string().bytes().map(|b| format!("%{b:02X}")).collect(),
        })
        .collect()
}

pub fn expires_at(now: DateTime<Utc>) -> DateTime<Utc> {
    now + CODE_TTL
}

/// The link as a QR code made of half-block characters, for the terminal.
/// The characters draw the code's dark squares in the text colour, so a dark
/// terminal shows it light on dark, which phones' scanners can't read
/// (2026-12-08). With `colour`, each line is black on white (ANSI: black
/// text, bright white background) whatever the terminal's own colours;
/// without (NO_COLOR, a Windows console that takes no colour codes), the
/// characters alone, right on a light terminal.
pub fn terminal_qr(text: &str, colour: bool) -> String {
    let Ok(code) = qrcode::QrCode::new(text.as_bytes()) else {
        return String::new();
    };
    let plain = code.render::<qrcode::render::unicode::Dense1x2>().quiet_zone(true).build();
    if !colour {
        return plain;
    }
    plain
        .lines()
        .map(|line| format!("{QR_COLOURS}{line}{QR_RESET}"))
        .collect::<Vec<_>>()
        .join("\n")
}

const QR_COLOURS: &str = "\x1b[30;107m";
const QR_RESET: &str = "\x1b[0m";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_are_random_and_hashed() {
        let a = random_secret();
        let b = random_secret();
        assert_ne!(a, b);
        assert_eq!(a.len(), 43);
        assert_eq!(hash_secret(&a).len(), 64);
        assert_eq!(hash_secret(&a), hash_secret(&a));
    }

    #[test]
    fn link_escapes_the_name_and_lists_addresses() {
        let lan = ["192.168.1.76:8443".to_string(), "10.0.0.5:8443".to_string()];
        let link = PairLink {
            hub_id: "h1",
            hub_name: "Mom & Dad's",
            lan: &lan,
            vpn: &[],
            fingerprint: "fp",
            code: "cc",
            public_key: "pk",
            helper: None,
        };
        assert_eq!(
            link.uri(),
            "camstead://pair?v=1&h=h1&n=Mom+%26+Dad%27s&a=192.168.1.76:8443,10.0.0.5:8443&fp=fp&c=cc&k=pk"
        );
    }

    #[test]
    fn link_lists_vpn_addresses_apart() {
        let lan = ["192.168.1.76:8443".to_string()];
        let vpn = [
            "100.101.102.103:8443".to_string(),
            "hub.tail1234.ts.net:8443".to_string(),
            "[fd7a::1]:8443".to_string(),
        ];
        let link = PairLink {
            hub_id: "h1",
            hub_name: "Home",
            lan: &lan,
            vpn: &vpn,
            fingerprint: "fp",
            code: "cc",
            public_key: "pk",
            helper: None,
        };
        assert_eq!(
            link.uri(),
            "camstead://pair?v=1&h=h1&n=Home&a=192.168.1.76:8443&x=100.101.102.103:8443,hub.tail1234.ts.net:8443,%5Bfd7a::1%5D:8443&fp=fp&c=cc&k=pk"
        );
    }

    #[test]
    fn link_names_the_helper_while_away_access_is_on() {
        let lan = ["192.168.1.76:8443".to_string()];
        let link = PairLink {
            hub_id: "h1",
            hub_name: "Home",
            lan: &lan,
            vpn: &[],
            fingerprint: "fp",
            code: "cc",
            public_key: "A6EHv_POEL4dcN0Y50vAmWfk1jCbpQ1fHdyGZBJVMbg",
            helper: Some("https://helper.example.net:8443/base"),
        };
        assert_eq!(
            link.uri(),
            "camstead://pair?v=1&h=h1&n=Home&a=192.168.1.76:8443&fp=fp&c=cc&k=A6EHv_POEL4dcN0Y50vAmWfk1jCbpQ1fHdyGZBJVMbg&r=https%3A%2F%2Fhelper.example.net%3A8443%2Fbase"
        );
    }

    #[test]
    fn terminal_qr_renders() {
        assert!(terminal_qr("camstead://pair?v=1", false).lines().count() > 10);
    }

    /// Coloured, every line is black on white and back to normal after; the
    /// quiet zone (4 modules: the first two rows, light) is white spaces,
    /// and the dark squares are the characters drawn in black (the finder's
    /// top edge, then its sides).
    #[test]
    fn terminal_qr_is_dark_on_white() {
        let plain = terminal_qr("camstead://pair?v=1", false);
        let coloured = terminal_qr("camstead://pair?v=1", true);
        assert_eq!(plain.lines().count(), coloured.lines().count());
        for (p, c) in plain.lines().zip(coloured.lines()) {
            assert_eq!(c, format!("\x1b[30;107m{p}\x1b[0m"));
        }
        assert!(plain.lines().take(2).all(|l| l.chars().all(|c| c == ' ')));
        assert!(
            plain
                .lines()
                .nth(2)
                .unwrap()
                .contains("\u{2588}\u{2580}\u{2580}\u{2580}\u{2580}\u{2580}\u{2588}")
        );
        assert!(!coloured.ends_with('\n'));
    }
}
