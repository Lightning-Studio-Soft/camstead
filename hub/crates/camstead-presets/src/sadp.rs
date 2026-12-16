//! Hikvision's SADP discovery (UDP 37020), as far as the hub needs it:
//! the `inquiry` probe and what a reply says about the device. No login, so
//! it can't count toward a lockout, and it finds cameras still waiting to
//! be activated, which ONVIF and ISAPI can't.
//!
//! Facts from the format as cameronnewman/hikvision-tooling's
//! `internal/sadp` (MIT) and MatrixEditor/hiktools' docs (MIT) describe it;
//! written here from those descriptions (NOTICE).

/// The multicast group and port devices listen on.
pub const GROUP: std::net::Ipv4Addr = std::net::Ipv4Addr::new(239, 255, 255, 250);
pub const PORT: u16 = 37020;

/// The inquiry, with a fresh `uuid` per search (devices echo it).
pub fn probe(uuid: &str) -> String {
    format!(r#"<?xml version="1.0" encoding="utf-8"?><Probe><Uuid>{uuid}</Uuid><Types>inquiry</Types></Probe>"#)
}

/// What a device said. Its serial number is in the reply too; the hub
/// doesn't keep it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SadpReply {
    pub ip: Option<String>,
    pub mac: Option<String>,
    /// `DeviceDescription`: the model, e.g. `DS-2CD2143G2-I`.
    pub model: Option<String>,
    pub device_type: Option<String>,
    /// `OEMInfo`, where an OEM's firmware names itself.
    pub oem: Option<String>,
    pub firmware: Option<String>,
    /// False: it ships without a password and wants one set first.
    pub activated: Option<bool>,
    pub http_port: Option<u16>,
    pub analog_channels: Option<u16>,
    pub digital_channels: Option<u16>,
}

impl SadpReply {
    /// A recorder: it says it has channels, or its model reads like one.
    pub fn is_recorder(&self) -> bool {
        let channels = self.analog_channels.unwrap_or(0) + self.digital_channels.unwrap_or(0);
        let model = self.model.as_deref().unwrap_or_default().to_ascii_uppercase();
        // Recorders are DS-7… and DS-9… (iDS- for AcuSense ones).
        channels > 1
            || model.contains("NVR")
            || model.contains("DVR")
            || ["DS-7", "DS-9", "IDS-7", "IDS-9"].iter().any(|p| model.starts_with(p))
    }
}

/// A `<ProbeMatch>` reply, or None for anything else (our own probe, which
/// multicast loops back, included).
pub fn parse(bytes: &[u8]) -> Option<SadpReply> {
    let text = std::str::from_utf8(bytes).ok()?;
    if !text.contains("<ProbeMatch") {
        return None;
    }
    let s = |name: &str| tag(text, name).map(str::trim).filter(|v| !v.is_empty()).map(str::to_string);
    let n = |name: &str| s(name).and_then(|v| v.parse().ok());
    Some(SadpReply {
        ip: s("IPv4Address").filter(|ip| ip.parse::<std::net::Ipv4Addr>().is_ok()),
        mac: s("MAC").and_then(|m| crate::neighbours::normal_mac(&m)),
        model: s("DeviceDescription"),
        device_type: s("DeviceType"),
        oem: s("OEMInfo"),
        firmware: s("SoftwareVersion"),
        activated: s("Activated").map(|v| v.eq_ignore_ascii_case("true")),
        http_port: n("HttpPort"),
        analog_channels: n("AnalogChannelNum"),
        digital_channels: n("DigitalChannelNum"),
    })
}

/// The text inside the first `<name>…</name>`.
fn tag<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let open = format!("<{name}>");
    let close = format!("</{name}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&close)? + start;
    Some(&xml[start..end])
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A reply in the documented shape; the serial, MAC tail and address
    /// are made up.
    pub(crate) const CAMERA: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<ProbeMatch>
<Uuid>7F3A0C1E-0000-4000-8000-000000000001</Uuid>
<Types>inquiry</Types>
<DeviceType>139264</DeviceType>
<DeviceDescription>DS-2CD2143G2-I</DeviceDescription>
<DeviceSN>DS-2CD2143G2-I20260101AAWRX00000001</DeviceSN>
<CommandPort>8000</CommandPort>
<HttpPort>80</HttpPort>
<MAC>c0-56-e3-00-00-01</MAC>
<IPv4Address>192.0.2.64</IPv4Address>
<IPv4SubnetMask>255.255.255.0</IPv4SubnetMask>
<IPv4Gateway>192.0.2.1</IPv4Gateway>
<DHCP>true</DHCP>
<AnalogChannelNum>0</AnalogChannelNum>
<DigitalChannelNum>1</DigitalChannelNum>
<SoftwareVersion>V5.7.15build 230320</SoftwareVersion>
<DSPVersion>V7.3 build 230320</DSPVersion>
<Activated>false</Activated>
<PasswordResetAbility>true</PasswordResetAbility>
<HCPlatformEnable>false</HCPlatformEnable>
</ProbeMatch>"#;

    pub(crate) const RECORDER: &str = r#"<?xml version="1.0" encoding="UTF-8"?><ProbeMatch><Uuid>7F3A0C1E-0000-4000-8000-000000000001</Uuid><Types>inquiry</Types><DeviceType>8483</DeviceType><DeviceDescription>DS-7608NI-K2</DeviceDescription><DeviceSN>DS-7608NI-K20820260101CCRRJ00000002WCVU</DeviceSN><HttpPort>80</HttpPort><MAC>44-19-b6-00-00-02</MAC><IPv4Address>192.0.2.65</IPv4Address><AnalogChannelNum>0</AnalogChannelNum><DigitalChannelNum>8</DigitalChannelNum><Activated>true</Activated></ProbeMatch>"#;

    #[test]
    fn the_probe_names_its_search() {
        let p = probe("ABC");
        assert!(p.contains("<Uuid>ABC</Uuid>") && p.contains("<Types>inquiry</Types>"));
        assert_eq!(parse(p.as_bytes()), None, "our own probe isn't a device");
    }

    #[test]
    fn a_camera_waiting_for_its_password() {
        let r = parse(CAMERA.as_bytes()).unwrap();
        assert_eq!(r.model.as_deref(), Some("DS-2CD2143G2-I"));
        assert_eq!(r.ip.as_deref(), Some("192.0.2.64"));
        assert_eq!(r.mac.as_deref(), Some("c0:56:e3:00:00:01"));
        assert_eq!(r.activated, Some(false));
        assert_eq!(r.http_port, Some(80));
        assert!(!r.is_recorder());
        assert!(!format!("{r:?}").contains("AAWRX"), "the serial isn't kept");
    }

    #[test]
    fn a_recorder_says_its_channels() {
        let r = parse(RECORDER.as_bytes()).unwrap();
        assert_eq!(r.digital_channels, Some(8));
        assert!(r.is_recorder());
        assert_eq!(r.activated, Some(true));
    }

    #[test]
    fn junk_is_nothing() {
        assert_eq!(parse(b"\xff\xfe"), None);
        assert_eq!(parse(b"<Probe><Uuid>x</Uuid></Probe>"), None);
        let r = parse(b"<ProbeMatch><IPv4Address>not an ip</IPv4Address></ProbeMatch>").unwrap();
        assert_eq!(r.ip, None);
    }
}
