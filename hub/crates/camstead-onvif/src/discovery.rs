//! WS-Discovery: a `Probe` for network video transmitters, multicast to
//! 239.255.255.250:3702 and to each address of the hub's /24s; each ONVIF
//! camera answers with its device service address and scopes (name,
//! hardware).

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

use crate::soap;

pub const MULTICAST: (Ipv4Addr, u16) = (Ipv4Addr::new(239, 255, 255, 250), 3702);

/// A camera that answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// The address it answered from.
    pub host: String,
    /// Its device service.
    pub device_url: String,
    pub name: Option<String>,
    /// Its `hardware` scope: the model, as the maker writes it.
    pub model: Option<String>,
    /// Who made it, from a `mfr`/`manufacturer` scope or a maker's name at
    /// the start of its name or model (`HIKVISION DS-2CD2143G2-I`).
    pub maker: Option<String>,
}

impl Found {
    /// "Hikvision DS-2CD2143G2-I": the maker and the model, once each.
    pub fn label(&self) -> Option<String> {
        label(self.maker.as_deref(), self.model.as_deref())
    }
}

/// The makers' names as they write them, for names cameras shout
/// (`HIKVISION`, `TP-LINK`) and the start of a scope.
const MAKERS: &[(&str, &str)] = &[
    ("hikvision", "Hikvision"),
    ("dahua", "Dahua"),
    ("tp-link", "TP-Link"),
    ("tplink", "TP-Link"),
    ("tapo", "TP-Link"),
    ("reolink", "Reolink"),
    ("axis", "Axis"),
    ("uniview", "Uniview"),
    ("unv", "Uniview"),
    ("hanwha", "Hanwha"),
    ("samsung", "Hanwha"),
    ("wisenet", "Hanwha"),
    ("amcrest", "Amcrest"),
    ("lorex", "Lorex"),
    ("annke", "Annke"),
    ("bosch", "Bosch"),
    ("i-pro", "i-PRO"),
    ("panasonic", "i-PRO"),
    ("vivotek", "Vivotek"),
    ("mobotix", "Mobotix"),
    ("foscam", "Foscam"),
    ("imou", "Imou"),
    ("ezviz", "Ezviz"),
    ("xiongmai", "Xiongmai"),
    ("vigi", "TP-Link"),
    ("hiwatch", "HiWatch"),
    ("hilook", "HiLook"),
    ("sricam", "Sricam"),
    ("d-link", "D-Link"),
    ("dlink", "D-Link"),
];

/// A maker's name written its way (`HIKVISION` → `Hikvision`); one not
/// listed as given, in title case when it's all capitals.
pub fn maker_name(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() || raw.eq_ignore_ascii_case("onvif") || raw.eq_ignore_ascii_case("manufacturer") {
        return None;
    }
    let lower = raw.to_ascii_lowercase();
    if let Some((_, name)) = MAKERS.iter().find(|(k, _)| lower == *k) {
        return Some((*name).to_string());
    }
    if raw.chars().all(|c| !c.is_lowercase()) && raw.len() > 3 {
        let mut c = raw.chars();
        let first = c.next()?;
        return Some(first.to_uppercase().chain(c.flat_map(char::to_lowercase)).collect());
    }
    Some(raw.to_string())
}

/// A known maker at the start of `text` (`HIKVISION DS-2CD…`, `Dahua IPC…`):
/// the maker and what's left.
fn leading_maker(text: &str) -> Option<(String, String)> {
    let (first, rest) = text.trim().split_once([' ', '_']).unwrap_or((text.trim(), ""));
    let lower = first.to_ascii_lowercase();
    let (_, name) = MAKERS.iter().find(|(k, _)| lower == *k)?;
    Some(((*name).to_string(), rest.trim().to_string()))
}

/// "Maker Model", without the maker twice.
pub fn label(maker: Option<&str>, model: Option<&str>) -> Option<String> {
    let model = model.map(str::trim).filter(|m| !m.is_empty());
    match (maker, model) {
        (Some(maker), Some(model)) if model.to_ascii_lowercase().starts_with(&maker.to_ascii_lowercase()) => Some(model.to_string()),
        (Some(maker), Some(model)) => Some(format!("{maker} {model}")),
        (Some(maker), None) => Some(maker.to_string()),
        (None, model) => model.map(str::to_string),
    }
}

pub fn probe_message(message_id: &str) -> String {
    format!(
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>",
            "<s:Envelope xmlns:s=\"http://www.w3.org/2003/05/soap-envelope\" ",
            "xmlns:a=\"http://schemas.xmlsoap.org/ws/2004/08/addressing\" ",
            "xmlns:d=\"http://schemas.xmlsoap.org/ws/2005/04/discovery\" ",
            "xmlns:dn=\"http://www.onvif.org/ver10/network/wsdl\">",
            "<s:Header><a:Action s:mustUnderstand=\"1\">http://schemas.xmlsoap.org/ws/2005/04/discovery/Probe</a:Action>",
            "<a:MessageID>urn:uuid:{id}</a:MessageID>",
            "<a:To s:mustUnderstand=\"1\">urn:schemas-xmlsoap-org:ws:2005:04:discovery</a:To></s:Header>",
            "<s:Body><d:Probe><d:Types>dn:NetworkVideoTransmitter</d:Types></d:Probe></s:Body></s:Envelope>"
        ),
        id = message_id
    )
}

/// A `ProbeMatches` answer from `from`.
pub fn parse_match(xml: &str, from: &str) -> Option<Found> {
    let doc = soap::parse(xml).ok()?;
    let m = soap::find(doc.root(), "ProbeMatch")?;
    let xaddrs = soap::text(m, "XAddrs")?;
    // Several addresses: the one on the host that answered, else the first.
    let device_url = xaddrs
        .split_whitespace()
        .find(|u| u.contains(&format!("//{from}")))
        .or_else(|| xaddrs.split_whitespace().next())?
        .to_string();
    let scopes = soap::text(m, "Scopes").unwrap_or("");
    let scope = |kind: &str| {
        scopes
            .split_whitespace()
            .find_map(|s| {
                let rest = s.strip_prefix("onvif://www.onvif.org/")?;
                let (k, v) = rest.split_once('/')?;
                k.eq_ignore_ascii_case(kind).then_some(v)
            })
            .map(percent_decode)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    };
    let name = scope("name");
    let mut model = scope("hardware");
    let mut maker = scope("mfr")
        .or_else(|| scope("manufacturer"))
        .or_else(|| scope("brand"))
        .and_then(|m| maker_name(&m));
    // A maker at the start of the model, or of the name (Hikvision names
    // itself `HIKVISION DS-2CD…`).
    if maker.is_none()
        && let Some((m, rest)) = model.as_deref().and_then(leading_maker)
    {
        maker = Some(m);
        model = Some(rest).filter(|r| !r.is_empty()).or(model);
    }
    if maker.is_none() {
        maker = name.as_deref().and_then(leading_maker).map(|(m, _)| m);
    }
    Some(Found {
        host: from.to_string(),
        device_url,
        name,
        model,
        maker,
    })
}

fn percent_decode(s: &str) -> String {
    let hex = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let decoded = match bytes[i] {
            b'%' if i + 2 < bytes.len() => hex(bytes[i + 1]).zip(hex(bytes[i + 2])).map(|(a, b)| a * 16 + b),
            _ => None,
        };
        match (decoded, bytes[i]) {
            (Some(b), _) => {
                out.push(b);
                i += 3;
            }
            (None, b'+') => {
                out.push(b' ');
                i += 1;
            }
            (None, b) => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Where to send probes for a hub at `lan`: the multicast group, then every
/// other address of each /24. A camera answers a multicast probe straight
/// to the hub, which a firewall that tracks connections drops (NixOS's, a
/// container's); its answer to a probe sent to itself gets through.
pub fn targets(lan: &[IpAddr]) -> Vec<SocketAddr> {
    let mut out: Vec<SocketAddr> = vec![MULTICAST.into()];
    for ip in lan {
        let IpAddr::V4(v4) = ip else { continue };
        let [a, b, c, _] = v4.octets();
        out.extend(
            (1..=254u8)
                .map(|d| Ipv4Addr::new(a, b, c, d))
                .filter(|t| t != v4)
                .map(|t| SocketAddr::from((t, MULTICAST.1))),
        );
    }
    out.dedup();
    out
}

/// Sends a probe to each of `to` (the multicast group, cameras) and gathers
/// answers for `wait` after the last.
pub async fn search(to: &[SocketAddr], wait: Duration) -> Vec<Found> {
    let Ok(socket) = camstead_udp::bind((Ipv4Addr::UNSPECIFIED, 0)).await else {
        return Vec::new();
    };
    let _ = socket.set_multicast_ttl_v4(1);
    let mut id = [0u8; 16];
    let _ = aws_lc_rs::rand::fill(&mut id);
    let id = hex::encode(id);
    let message_id = format!("{}-{}-{}-{}-{}", &id[..8], &id[8..12], &id[12..16], &id[16..20], &id[20..]);
    let probe = probe_message(&message_id);
    let mut sent = 0;
    for (i, t) in to.iter().enumerate() {
        if socket.send_to(probe.as_bytes(), t).await.is_ok() {
            sent += 1;
        }
        // A short pause every 32 (~20 KB): no burst on a phone's Wi-Fi.
        if i % 32 == 31 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
    if sent == 0 {
        return Vec::new();
    }
    let mut found: Vec<Found> = Vec::new();
    let mut buf = vec![0u8; 16 * 1024];
    let deadline = tokio::time::Instant::now() + wait;
    while let Ok(Ok((n, from))) = tokio::time::timeout_at(deadline, socket.recv_from(&mut buf)).await {
        let Ok(xml) = std::str::from_utf8(&buf[..n]) else { continue };
        if let Some(f) = parse_match(xml, &from.ip().to_string())
            && !found.iter().any(|e| e.host == f.host)
        {
            found.push(f);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probes_go_to_the_group_and_each_neighbour() {
        let lan = [IpAddr::from([192, 168, 1, 76]), "fd00::1".parse().unwrap()];
        let t = targets(&lan);
        assert_eq!(t[0], SocketAddr::from(MULTICAST));
        assert_eq!(t.len(), 1 + 253);
        assert!(t.contains(&SocketAddr::from(([192, 168, 1, 200], 3702))));
        assert!(!t.contains(&SocketAddr::from(([192, 168, 1, 76], 3702))));
        assert_eq!(targets(&[]), vec![SocketAddr::from(MULTICAST)]);
    }

    #[test]
    fn a_probe_match_names_the_camera() {
        let xml = r#"<?xml version="1.0"?><SOAP-ENV:Envelope xmlns:SOAP-ENV="http://www.w3.org/2003/05/soap-envelope" xmlns:wsdd="http://schemas.xmlsoap.org/ws/2005/04/discovery"><SOAP-ENV:Body><wsdd:ProbeMatches><wsdd:ProbeMatch><wsdd:Types>dn:NetworkVideoTransmitter</wsdd:Types><wsdd:Scopes>onvif://www.onvif.org/type/video_encoder onvif://www.onvif.org/name/Back%20Yard onvif://www.onvif.org/hardware/E1%20Pro</wsdd:Scopes><wsdd:XAddrs>http://169.254.1.2:8000/onvif/device_service http://192.0.2.157:8000/onvif/device_service</wsdd:XAddrs></wsdd:ProbeMatch></wsdd:ProbeMatches></SOAP-ENV:Body></SOAP-ENV:Envelope>"#;
        assert_eq!(
            parse_match(xml, "192.0.2.157"),
            Some(Found {
                host: "192.0.2.157".into(),
                device_url: "http://192.0.2.157:8000/onvif/device_service".into(),
                name: Some("Back Yard".into()),
                model: Some("E1 Pro".into()),
                maker: None,
            })
        );
        assert!(parse_match("<a/>", "1.2.3.4").is_none());
        assert!(probe_message("x").contains("dn:NetworkVideoTransmitter"));
        assert_eq!(percent_decode("a%2Fb%zz+c"), "a/b%zz c");
    }

    fn scopes(list: &str) -> Found {
        let xml = format!(
            r#"<Envelope><Body><ProbeMatches><ProbeMatch><Scopes>{list}</Scopes><XAddrs>http://192.0.2.20/onvif/device_service</XAddrs></ProbeMatch></ProbeMatches></Body></Envelope>"#
        );
        parse_match(&xml, "192.0.2.20").unwrap()
    }

    #[test]
    fn the_maker_comes_from_the_scopes() {
        // Hikvision's shape: the maker in the name, the model in hardware.
        let hik = scopes(
            "onvif://www.onvif.org/type/video_encoder onvif://www.onvif.org/Profile/Streaming onvif://www.onvif.org/hardware/DS-2CD2143G2-I onvif://www.onvif.org/name/HIKVISION%20DS-2CD2143G2-I onvif://www.onvif.org/location/city/hangzhou",
        );
        assert_eq!(hik.maker.as_deref(), Some("Hikvision"));
        assert_eq!(hik.label().as_deref(), Some("Hikvision DS-2CD2143G2-I"));
        // A `mfr` scope, any case.
        let mfr = scopes("onvif://www.onvif.org/hardware/IPC-HDW2431T onvif://www.onvif.org/mfr/Dahua onvif://www.onvif.org/name/Porch");
        assert_eq!((mfr.maker.as_deref(), mfr.name.as_deref()), (Some("Dahua"), Some("Porch")));
        assert_eq!(mfr.label().as_deref(), Some("Dahua IPC-HDW2431T"));
        // The maker leading the model.
        let lead = scopes("onvif://www.onvif.org/hardware/UNV%20IPC2124LB");
        assert_eq!(lead.label().as_deref(), Some("Uniview IPC2124LB"));
        // Nothing to tell: the model alone; the virtual device's "Onvif" isn't a maker.
        let bare = scopes("onvif://www.onvif.org/hardware/C200 onvif://www.onvif.org/name/TP-IPC");
        assert_eq!((bare.maker.as_deref(), bare.label().as_deref()), (None, Some("C200")));
        assert_eq!(maker_name("Onvif"), None);
        assert_eq!(maker_name("HIKVISION").as_deref(), Some("Hikvision"));
        assert_eq!(maker_name("TP-LINK").as_deref(), Some("TP-Link"));
        assert_eq!(maker_name("GENERIC").as_deref(), Some("Generic"));
        assert_eq!(maker_name("IPC").as_deref(), Some("IPC"));
        assert_eq!(label(Some("Reolink"), Some("Reolink E1 Pro")).as_deref(), Some("Reolink E1 Pro"));
        assert_eq!(label(Some("Axis"), None).as_deref(), Some("Axis"));
    }
}
