//! What the hub heard from a device on the home network, and the preset it
//! suggests from that (ADR 0052). WS-Discovery's own reading of a camera
//! (its manufacturer and model) belongs to the ONVIF driver; here it only
//! adds its words to the rest.
//!
//! Strongest first: a maker's own discovery reply (SADP, DHIP) settles it;
//! then a web server's name or an ONVIF manufacturer; then the ports a
//! line opens together (Tapo's 443, 554, 2020 and 8800); a MAC prefix only
//! tips the balance, or names a device that serves RTSP.

use crate::catalog::{Catalog, Preset};
use crate::dhip::DhipReply;
use crate::sadp::SadpReply;

/// Ports too many devices open to say anything on their own.
const COMMON: &[u16] = &[80, 443, 554, 8080, 8000];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Fingerprint {
    pub host: String,
    /// From the neighbour table, or the device's own reply.
    pub mac: Option<String>,
    /// Ports that took a connection.
    pub open: Vec<u16>,
    /// Its web server's name and login realm ([`crate::http::banner`]).
    pub http: Option<String>,
    pub sadp: Option<SadpReply>,
    pub dhip: Option<DhipReply>,
    /// What ONVIF discovery read (its name and model), when it found it.
    pub onvif: Vec<String>,
}

impl Fingerprint {
    /// The model the device named, where it did.
    pub fn model(&self) -> Option<&str> {
        self.sadp
            .as_ref()
            .and_then(|s| s.model.as_deref())
            .or_else(|| self.dhip.as_ref().and_then(|d| d.model.as_deref()))
    }
}

/// A preset for a device, and the name to show for it.
#[derive(Debug, Clone)]
pub struct Suggestion<'a> {
    pub preset: &'a Preset,
    /// The brand, or the OEM name it's sold under (HiWatch, Loryta).
    pub brand: String,
    pub model: Option<String>,
}

impl<'a> Suggestion<'a> {
    fn of(preset: &'a Preset, f: &Fingerprint) -> Self {
        Self {
            preset,
            brand: preset.brand.clone(),
            model: f.model().map(str::to_string),
        }
    }

    fn named(mut self, brand: &str) -> Self {
        self.brand = brand.to_string();
        self
    }
}

/// The listed preset the device looks most like, if anything says so.
pub fn suggest<'a>(catalog: &'a Catalog, f: &Fingerprint) -> Option<Suggestion<'a>> {
    let get = |id: &str| catalog.get(id).filter(|p| p.listed());
    if let Some(s) = &f.sadp {
        return hikvision_family(s, get, f);
    }
    if let Some(d) = &f.dhip {
        return dahua_family(d, get, f);
    }
    let mut best: Option<(usize, &Preset)> = None;
    for p in catalog.presets.iter().filter(|p| p.listed()) {
        let score = score(p, f);
        if score > best.map_or(0, |(s, _)| s) {
            best = Some((score, p));
        }
    }
    best.filter(|(s, _)| *s >= 20).map(|(_, p)| Suggestion::of(p, f))
}

fn score(p: &Preset, f: &Fingerprint) -> usize {
    let m = &p.matches;
    let mut score = 0;
    if let Some(h) = &f.http
        && m.http.iter().any(|w| h.to_ascii_lowercase().contains(&w.to_ascii_lowercase()))
    {
        score += 60;
    }
    if f.onvif.iter().any(|n| m.onvif.iter().any(|w| names(n, w))) {
        score += 50;
    }
    if !m.ports.is_empty() && m.ports.iter().all(|port| f.open.contains(port)) && m.ports.iter().any(|port| !COMMON.contains(port)) {
        score += 10 * m.ports.len();
    }
    let streams = p.rtsp.as_ref().is_some_and(|r| r.ports.iter().any(|port| f.open.contains(port)));
    if let Some(mac) = &f.mac
        && m.oui.iter().any(|o| has_prefix(mac, o))
        && (score > 0 || streams)
    {
        score += 20;
    }
    score
}

/// `name` is `word`, or starts with it and then something that isn't a
/// letter or digit ("HIKVISION DS-2CD…", not "Generalized").
fn names(name: &str, word: &str) -> bool {
    let (n, w) = (name.trim().to_ascii_lowercase(), word.to_ascii_lowercase());
    n == w
        || n.strip_prefix(&w)
            .is_some_and(|rest| rest.starts_with(|c: char| !c.is_ascii_alphanumeric()))
}

/// Whether `mac` (`c0:56:e3:00:00:01`) starts with `oui` (`C0:56:E3`, or a
/// longer `10:DC:B6:5`).
pub fn has_prefix(mac: &str, oui: &str) -> bool {
    let hex = |s: &str| s.chars().filter(char::is_ascii_hexdigit).collect::<String>().to_ascii_lowercase();
    let (mac, oui) = (hex(mac), hex(oui));
    !oui.is_empty() && mac.starts_with(&oui)
}

fn hikvision_family<'a>(s: &SadpReply, get: impl Fn(&str) -> Option<&'a Preset>, f: &Fingerprint) -> Option<Suggestion<'a>> {
    let model = s.model.as_deref().unwrap_or_default().to_ascii_uppercase();
    let oem = s.oem.as_deref().unwrap_or_default().to_ascii_uppercase();
    let recorder = s.is_recorder();
    let pick = |id: &str| get(id).map(|p| Suggestion::of(p, f));
    if oem.contains("ANNKE") {
        return pick("annke");
    }
    if model.starts_with("CS-") {
        return pick("ezviz");
    }
    if model.starts_with("CMIP") || model.starts_with("PTZIP") || oem.contains("LTS") {
        return pick("lts-platinum");
    }
    let hik = if recorder { "hikvision-nvr" } else { "hikvision" };
    let s = pick(hik)?;
    // The value lines name themselves by their model's first letters.
    Some(
        if ["HWI-", "HWN-", "HWT-", "HWP-", "HWD-", "HWK-"]
            .iter()
            .any(|p| model.starts_with(p))
        {
            s.named("HiWatch")
        } else if ["IPC-", "NVR-", "DVR-", "PTZ-"].iter().any(|p| model.starts_with(p)) {
            s.named("HiLook")
        } else {
            s
        },
    )
}

fn dahua_family<'a>(d: &DhipReply, get: impl Fn(&str) -> Option<&'a Preset>, f: &Fingerprint) -> Option<Suggestion<'a>> {
    let vendor = d.vendor.as_deref().unwrap_or_default().to_ascii_lowercase();
    let pick = |id: &str| get(id).map(|p| Suggestion::of(p, f));
    let (camera, recorder, doorbell) = if vendor.contains("amcrest") {
        ("amcrest", "amcrest-nvr", "amcrest-doorbell")
    } else if vendor.contains("lorex") {
        ("lorex", "lorex", "lorex")
    } else if vendor.contains("imou") || vendor.contains("lechange") {
        ("imou", "imou", "imou")
    } else if vendor.contains("empiretech") || vendor.contains("loryta") {
        ("empiretech", "empiretech", "empiretech")
    } else if vendor.replace(' ', "").contains("icrealtime") {
        ("ic-realtime", "ic-realtime", "ic-realtime")
    } else {
        ("dahua", "dahua-nvr", "dahua-vto")
    };
    if d.is_doorbell() {
        pick(doorbell)
    } else if d.is_recorder() {
        pick(recorder)
    } else {
        pick(camera)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::catalog;

    fn print(host: &str) -> Fingerprint {
        Fingerprint {
            host: host.into(),
            ..Default::default()
        }
    }

    fn id(f: &Fingerprint) -> Option<String> {
        suggest(catalog(), f).map(|s| s.preset.id.clone())
    }

    #[test]
    fn sadp_settles_it_for_hikvision_and_its_oems() {
        let mut f = print("192.168.1.64");
        f.sadp = crate::sadp::parse(crate::sadp::tests::CAMERA.as_bytes());
        let s = suggest(catalog(), &f).unwrap();
        assert_eq!((s.preset.id.as_str(), s.brand.as_str()), ("hikvision", "Hikvision"));
        assert_eq!(s.model.as_deref(), Some("DS-2CD2143G2-I"));
        f.sadp = crate::sadp::parse(crate::sadp::tests::RECORDER.as_bytes());
        assert_eq!(id(&f).as_deref(), Some("hikvision-nvr"));
        let hiwatch = SadpReply {
            model: Some("HWI-B121H".into()),
            ..Default::default()
        };
        f.sadp = Some(hiwatch);
        let s = suggest(catalog(), &f).unwrap();
        assert_eq!((s.preset.id.as_str(), s.brand.as_str()), ("hikvision", "HiWatch"));
        f.sadp = Some(SadpReply {
            model: Some("CS-C6N-A0-1C2WFR".into()),
            ..Default::default()
        });
        assert_eq!(id(&f).as_deref(), Some("ezviz"));
        f.sadp = Some(SadpReply {
            model: Some("I91BM".into()),
            oem: Some("ANNKE".into()),
            ..Default::default()
        });
        assert_eq!(id(&f).as_deref(), Some("annke"));
    }

    #[test]
    fn dhip_settles_it_for_dahua_and_its_oems() {
        let mut f = print("192.168.1.100");
        let reply = |class, model, vendor, remote| crate::dhip::parse(&crate::dhip::tests::reply(class, model, vendor, remote));
        f.dhip = reply("IPC", "IPC-HDW2431T-AS-S2", "Dahua", 0);
        assert_eq!(id(&f).as_deref(), Some("dahua"));
        f.dhip = reply("NVR", "DHI-NVR4108HS-8P-4KS2", "General", 8);
        assert_eq!(id(&f).as_deref(), Some("dahua-nvr"));
        f.dhip = reply("VTO", "VTO2202F-P", "Dahua", 0);
        assert_eq!(id(&f).as_deref(), Some("dahua-vto"));
        f.dhip = reply("IPC", "IP4M-1041B", "Amcrest", 0);
        assert_eq!(id(&f).as_deref(), Some("amcrest"));
        f.dhip = reply("NVR", "N841A6", "Lorex", 8);
        assert_eq!(id(&f).as_deref(), Some("lorex"));
    }

    #[test]
    fn tapo_by_its_ports() {
        let mut f = print("192.168.1.30");
        f.open = vec![443, 554, 2020, 8800];
        assert_eq!(id(&f).as_deref(), Some("tapo"));
        // RTSP alone is any camera.
        f.open = vec![554];
        assert_eq!(id(&f), None);
    }

    #[test]
    fn web_servers_and_onvif_names() {
        let mut f = print("192.168.1.50");
        f.http = Some("uc-httpd 1.0.0".into());
        assert_eq!(id(&f).as_deref(), Some("xiongmai"));
        f.http = Some("DNVRS-Webs".into());
        assert_eq!(id(&f).as_deref(), Some("hikvision-nvr"));
        let mut f = print("192.168.1.51");
        f.onvif = vec!["AXIS".into(), "P3245-LV".into()];
        assert_eq!(id(&f).as_deref(), Some("axis"));
        f.onvif = vec!["Generalized Camera".into()];
        assert_eq!(id(&f), None, "a word, not a prefix of one");
    }

    #[test]
    fn a_mac_prefix_alone_needs_an_rtsp_port() {
        let mut f = print("192.168.1.80");
        f.mac = Some("74:3f:c2:00:00:09".into());
        assert_eq!(id(&f), None, "a Hikvision MAC with nothing open could be anything");
        f.open = vec![554];
        assert_eq!(id(&f).as_deref(), Some("hikvision"));
        assert!(has_prefix("10:dc:b6:51:00:00", "10:DC:B6:5"));
        assert!(!has_prefix("10:dc:b6:41:00:00", "10:DC:B6:5"));
    }
}
