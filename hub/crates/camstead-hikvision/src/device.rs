//! What a device says about itself: `/ISAPI/System/deviceInfo`, its
//! capability documents (`/ISAPI/System/capabilities`, a channel's
//! `/ISAPI/Smart/capabilities`), its ports (`/ISAPI/Security/adminAccesses`)
//! and, on an NVR or DVR, its channels
//! (`/ISAPI/ContentMgmt/InputProxy/channels` and their `status`; a hybrid
//! DVR's analog inputs from `/ISAPI/System/Video/inputs/channels`).

use std::collections::BTreeSet;

use camstead_core::api::Detection;

use crate::xml;

/// `/ISAPI/System/deviceInfo`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeviceInfo {
    pub name: Option<String>,
    pub model: Option<String>,
    pub serial: Option<String>,
    pub mac: Option<String>,
    pub firmware: Option<String>,
    /// `firmwareReleasedDate`, e.g. `build 220112`.
    pub firmware_date: Option<String>,
    /// `deviceType`: `IPCamera`, `IPDome`, `NVR`, `DVR`, `HybirdNVR` (sic)…
    pub device_type: Option<String>,
}

impl DeviceInfo {
    /// An NVR, DVR or encoder: cameras behind it, added one channel at a
    /// time.
    pub fn is_recorder(&self) -> bool {
        let t = self.device_type.as_deref().unwrap_or_default().to_ascii_uppercase();
        ["NVR", "DVR", "DVS"].iter().any(|k| t.contains(k))
    }

    /// A DVR with analog inputs of its own (IP channels numbered after them).
    pub fn has_analog_inputs(&self) -> bool {
        let t = self.device_type.as_deref().unwrap_or_default().to_ascii_uppercase();
        t.contains("DVR") || t.contains("HYBIRD") || t.contains("HYBRID")
    }

    /// The firmware's build date (`yymmdd`), from `build 210628`.
    pub fn build(&self) -> Option<u32> {
        let date = self.firmware_date.as_deref()?;
        let digits: String = date.chars().filter(char::is_ascii_digit).collect();
        (digits.len() == 6).then(|| digits.parse().ok()).flatten()
    }

    /// Firmware built before 2021-06-28 has CVE-2021-36260 (unauthenticated
    /// command injection, in CISA's known-exploited list); 2014-2016 builds
    /// also CVE-2017-7921 (a login bypass).
    pub fn known_exploited(&self) -> Option<&'static str> {
        let build = self.build()?;
        // `yymmdd`: 140101-161231 is 2014-2016.
        if (140_101..=161_231).contains(&build) {
            Some("CVE-2017-7921 and CVE-2021-36260")
        } else if build < 210_628 {
            Some("CVE-2021-36260")
        } else {
            None
        }
    }
}

pub fn parse_device_info(text: &str) -> Result<DeviceInfo, String> {
    let doc = xml::parse(text.trim())?;
    let root = doc.root_element();
    if root.tag_name().name() != "DeviceInfo" {
        return Err(format!("expected DeviceInfo, got {}", root.tag_name().name()));
    }
    let s = |name: &str| xml::child_text(root, name).map(str::to_string);
    Ok(DeviceInfo {
        name: s("deviceName"),
        model: s("model"),
        serial: s("serialNumber"),
        mac: s("macAddress"),
        firmware: s("firmwareVersion"),
        firmware_date: s("firmwareReleasedDate"),
        device_type: s("deviceType"),
    })
}

/// The brand an OEM unit's model names: the same firmware is sold as
/// HiWatch, HiLook, LTS Platinum, Ezviz and others.
pub fn brand_of(model: &str) -> &'static str {
    let m = model.trim().to_ascii_uppercase();
    let starts = |p: &[&str]| p.iter().any(|p| m.starts_with(p));
    if starts(&["HWI-", "HWN-", "HWT-", "HWP-", "HWD-"]) {
        "HiWatch"
    } else if starts(&["IPC-", "NVR-", "DVR-", "PTZ-N", "THC-"]) {
        "HiLook"
    } else if starts(&["CMIP", "PTZIP", "LTN"]) {
        "LTS"
    } else if starts(&["CS-"]) {
        "Ezviz"
    } else {
        "Hikvision"
    }
}

/// What a capability document says the device does: every `isSupport…`
/// that's true, and the words its elements and choices use.
#[derive(Debug, Clone, Default)]
pub struct Caps {
    supported: BTreeSet<String>,
    /// Element names and the choices of `opt` lists, lowercase.
    words: BTreeSet<String>,
}

impl Caps {
    pub fn read(texts: &[&str]) -> Self {
        let mut caps = Caps::default();
        for text in texts {
            let Ok(doc) = xml::parse(text.trim()) else { continue };
            for node in doc.descendants().filter(|n| n.is_element()) {
                let name = node.tag_name().name();
                if name.starts_with("isSupport") {
                    // Its value says it; its name alone doesn't.
                    if matches!(xml::own_text(node), Some("true" | "1")) {
                        caps.supported.insert(name.to_ascii_lowercase());
                    }
                } else {
                    caps.words.insert(name.to_ascii_lowercase());
                }
                caps.words.extend(xml::options(node).into_iter().map(|o| o.to_ascii_lowercase()));
            }
        }
        caps
    }

    pub fn supports(&self, name: &str) -> bool {
        self.supported.contains(&name.to_ascii_lowercase())
    }

    /// A name or a choice contains `part`.
    fn mentions(&self, part: &str) -> bool {
        self.words.iter().any(|w| w.contains(part))
    }

    /// The kinds the device can report: motion always; people and vehicles
    /// when it tells them apart (AcuSense: `human`/`vehicle` targets, or a
    /// `…HumanVehicle…` capability); animals; a doorbell's visitors.
    pub fn detections(&self, device_type: Option<&str>) -> Vec<Detection> {
        let mut kinds = vec![Detection::Motion];
        let supported = |w: &str| self.supported.iter().any(|s| s.contains(w));
        if supported("human") || self.mentions("human") || supported("facedetect") {
            kinds.push(Detection::Person);
        }
        if supported("vehicle") || self.mentions("vehicle") {
            kinds.push(Detection::Vehicle);
        }
        if supported("animal") || self.mentions("animal") || self.words.contains("pet") {
            kinds.push(Detection::Pet);
        }
        let t = device_type.unwrap_or_default().to_ascii_lowercase();
        if supported("doorbell") || self.mentions("doorbell") || t.contains("intercom") || t.contains("doorbell") {
            kinds.push(Detection::Visitor);
        }
        kinds
    }
}

/// The ports `/ISAPI/Security/adminAccesses` lists: `(protocol, port)`.
pub fn parse_ports(text: &str) -> Vec<(String, u16)> {
    let Ok(doc) = xml::parse(text.trim()) else { return Vec::new() };
    xml::find_all(doc.root_element(), "AdminAccessProtocol")
        .filter(|p| xml::child_bool(*p, "enabled") != Some(false))
        .filter_map(|p| {
            Some((
                xml::child_text(p, "protocol")?.to_ascii_uppercase(),
                xml::child_text(p, "portNo")?.parse().ok()?,
            ))
        })
        .collect()
}

/// The device's RTSP port (554 when it doesn't say).
pub fn rtsp_port(text: &str) -> u16 {
    parse_ports(text)
        .into_iter()
        .find(|(p, _)| p == "RTSP")
        .map_or(554, |(_, port)| port)
}

/// One camera behind an NVR or DVR.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Channel {
    /// The device's own number (1-based): its streams are `{id}01`, `{id}02`.
    pub id: u32,
    pub name: Option<String>,
    pub model: Option<String>,
    pub online: bool,
}

/// `/ISAPI/ContentMgmt/InputProxy/channels` (IP cameras) or
/// `/ISAPI/System/Video/inputs/channels` (a DVR's analog inputs).
pub fn parse_channels(text: &str) -> Vec<Channel> {
    let Ok(doc) = xml::parse(text.trim()) else { return Vec::new() };
    let root = doc.root_element();
    let mut out: Vec<Channel> = ["InputProxyChannel", "VideoInputChannel"]
        .iter()
        .flat_map(|name| xml::find_all(root, name).collect::<Vec<_>>())
        .filter_map(|c| {
            let id = xml::child_u32(c, "id")?;
            let model = xml::child(c, "sourceInputPortDescriptor").and_then(|d| xml::child_text(d, "model"));
            let name = xml::child_text(c, "name");
            // An analog input is there when the DVR says it has a signal.
            let online = match c.tag_name().name() {
                "VideoInputChannel" => xml::child_text(c, "resDesc").is_none_or(|r| !r.eq_ignore_ascii_case("NO VIDEO")),
                _ => true,
            };
            Some(Channel {
                id,
                name: name.map(str::to_string),
                model: model.map(str::to_string),
                online,
            })
        })
        .collect();
    out.sort_by_key(|c| c.id);
    out.dedup_by_key(|c| c.id);
    out
}

/// `/ISAPI/ContentMgmt/InputProxy/channels/status`: which channels' cameras
/// answer the NVR (`online`).
pub fn parse_online(text: &str) -> Vec<(u32, bool)> {
    let Ok(doc) = xml::parse(text.trim()) else { return Vec::new() };
    xml::find_all(doc.root_element(), "InputProxyChannelStatus")
        .filter_map(|c| Some((xml::child_u32(c, "id")?, xml::child_bool(c, "online").unwrap_or(false))))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAMERA: &str = include_str!("../tests/fixtures/device_info_camera.xml");
    const NVR: &str = include_str!("../tests/fixtures/device_info_nvr.xml");

    #[test]
    fn reads_a_camera_and_an_nvr() {
        let cam = parse_device_info(CAMERA).unwrap();
        assert_eq!(cam.model.as_deref(), Some("DS-2CD2387G2-LU"));
        assert_eq!(cam.firmware.as_deref(), Some("V5.7.15"));
        assert_eq!(cam.build(), Some(230_512));
        assert!(!cam.is_recorder());
        assert_eq!(cam.known_exploited(), None);
        let nvr = parse_device_info(NVR).unwrap();
        assert!(nvr.is_recorder() && !nvr.has_analog_inputs());
        assert!(parse_device_info("<ResponseStatus/>").is_err());
    }

    #[test]
    fn old_firmware_is_flagged() {
        let at = |date: &str| DeviceInfo {
            firmware_date: Some(date.into()),
            ..DeviceInfo::default()
        };
        assert_eq!(at("build 210627").known_exploited(), Some("CVE-2021-36260"));
        assert_eq!(at("build 160302").known_exploited(), Some("CVE-2017-7921 and CVE-2021-36260"));
        assert_eq!(at("build 210628").known_exploited(), None);
        assert_eq!(at("unknown").known_exploited(), None);
    }

    #[test]
    fn oem_models_name_their_brand() {
        assert_eq!(brand_of("DS-2CD2043G2-I"), "Hikvision");
        assert_eq!(brand_of("HWI-B121H"), "HiWatch");
        assert_eq!(brand_of("IPC-T260H"), "HiLook");
        assert_eq!(brand_of("CMIP3C42W-28"), "LTS");
        assert_eq!(brand_of("I91BM"), "Hikvision");
    }

    #[test]
    fn capabilities_say_what_is_detected() {
        let plain = Caps::read(&["<DeviceCap><SysCap><isSupportMotionDetection>true</isSupportMotionDetection></SysCap></DeviceCap>"]);
        assert_eq!(plain.detections(Some("IPCamera")), vec![Detection::Motion]);
        assert!(plain.supports("isSupportMotionDetection"));
        let acusense = Caps::read(&[include_str!("../tests/fixtures/capabilities_camera.xml")]);
        assert_eq!(
            acusense.detections(Some("IPCamera")),
            vec![Detection::Motion, Detection::Person, Detection::Vehicle]
        );
        let doorbell = Caps::read(&[]);
        assert!(doorbell.detections(Some("VideoIntercom")).contains(&Detection::Visitor));
    }

    #[test]
    fn ports_and_channels() {
        let ports = include_str!("../tests/fixtures/admin_accesses.xml");
        assert_eq!(rtsp_port(ports), 554);
        assert_eq!(rtsp_port(&ports.replace(">554<", ">8554<")), 8554);
        assert_eq!(rtsp_port("<AdminAccessProtocolList/>"), 554);
        let channels = parse_channels(include_str!("../tests/fixtures/input_proxy_channels.xml"));
        assert_eq!(channels.len(), 2);
        assert_eq!(channels[0].name.as_deref(), Some("Driveway"));
        assert_eq!(channels[1].model.as_deref(), Some("DS-2CD2143G2-IS"));
        let online = parse_online(include_str!("../tests/fixtures/input_proxy_status.xml"));
        assert_eq!(online, vec![(1, true), (2, false)]);
    }
}
