//! Dahua's discovery (UDP 37810): `DHDiscover.search` behind a 32-byte DHIP
//! header. No login. Dahua's own devices and its OEMs' (Amcrest, Dahua-made
//! Lorex, EmpireTech, IC Realtime, Imou) answer with their model, class
//! (IPC, NVR, VTO…) and channel counts.
//!
//! The frame's layout is from rroller/dahua's `discovery.py` (MIT), which
//! measured that bare JSON gets no reply and that the magic must be the
//! bytes "DHIP"; written here from that description (NOTICE).

pub const PORT: u16 = 37810;

const BODY: &str = r#"{"method":"DHDiscover.search","params":{"mac":"","uni":1}}"#;

/// The probe: header length (32, LE), "DHIP", 8 zero bytes (session and
/// request id), then the body's length as a little-endian u64, twice.
pub fn probe() -> Vec<u8> {
    let len = BODY.len() as u64;
    let mut out = Vec::with_capacity(32 + BODY.len());
    out.extend_from_slice(&32u32.to_le_bytes());
    out.extend_from_slice(b"DHIP");
    out.extend_from_slice(&[0; 8]);
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(BODY.as_bytes());
    out
}

/// What a device said about itself (its serial number is in it too; the
/// hub doesn't keep it).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DhipReply {
    /// `DeviceType`: the model, e.g. `IPC-HDW2431T-AS-S2`.
    pub model: Option<String>,
    /// `DeviceClass`: IPC, NVR, XVR, HCVR, VTO, VTH…
    pub class: Option<String>,
    /// `Vendor` or `Manufacturer`: who sells it (Dahua, Amcrest, Lorex…).
    pub vendor: Option<String>,
    pub ip: Option<String>,
    pub mac: Option<String>,
    pub http_port: Option<u16>,
    pub channels: Option<u16>,
    pub remote_channels: Option<u16>,
}

impl DhipReply {
    pub fn is_recorder(&self) -> bool {
        let class = self.class.as_deref().unwrap_or_default().to_ascii_uppercase();
        ["NVR", "XVR", "DVR", "HCVR"].iter().any(|c| class.contains(c)) || self.remote_channels.unwrap_or(0) > 0
    }

    pub fn is_doorbell(&self) -> bool {
        self.class.as_deref().is_some_and(|c| c.eq_ignore_ascii_case("VTO"))
    }
}

/// A reply's device description, or None for anything else (our own
/// probe, a reply without a model or serial).
pub fn parse(bytes: &[u8]) -> Option<DhipReply> {
    let start = bytes.iter().position(|b| *b == b'{')?;
    let text = String::from_utf8_lossy(&bytes[start..]);
    let text = text.trim_end_matches('\0');
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    let info = v.get("params")?.get("deviceInfo")?;
    let s = |key: &str| {
        info.get(key)
            .and_then(|x| x.as_str())
            .map(str::trim)
            .filter(|x| !x.is_empty())
            .map(str::to_string)
    };
    let n = |key: &str| {
        info.get(key)
            .and_then(serde_json::Value::as_u64)
            .and_then(|x| u16::try_from(x).ok())
    };
    if s("DeviceType").is_none() && s("SerialNo").is_none() {
        return None;
    }
    let ip = info
        .get("IPv4Address")
        .and_then(|a| a.get("IPAddress"))
        .and_then(|a| a.as_str())
        .filter(|a| a.parse::<std::net::Ipv4Addr>().is_ok())
        .map(str::to_string);
    let mac = v
        .get("mac")
        .and_then(|m| m.as_str())
        .or_else(|| info.get("MAC").and_then(|m| m.as_str()))
        .and_then(crate::neighbours::normal_mac);
    Some(DhipReply {
        model: s("DeviceType"),
        class: s("DeviceClass"),
        vendor: s("Vendor").or_else(|| s("Manufacturer")),
        ip,
        mac,
        http_port: n("HttpPort"),
        channels: n("VideoInputChannels"),
        remote_channels: n("RemoteVideoInputChannels"),
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A camera's reply in the shape rroller/dahua recorded: the header, then
    /// the JSON. Serial, MAC tail and address are made up.
    pub(crate) fn reply(class: &str, model: &str, vendor: &str, remote: u16) -> Vec<u8> {
        let body = format!(
            r#"{{"mac":"3c:ef:8c:00:00:0{remote}","method":"client.notifyDevInfo","params":{{"deviceInfo":{{"AlarmInputChannels":2,"DeviceClass":"{class}","DeviceType":"{model}","HttpPort":80,"IPv4Address":{{"DefaultGateway":"192.0.2.1","DhcpEnable":true,"IPAddress":"192.0.2.10{remote}","SubnetMask":"255.255.255.0"}},"Port":37777,"RemoteVideoInputChannels":{remote},"SerialNo":"7J0000PAZ00000{remote}","Vendor":"{vendor}","Version":"2.840.0000000.12.R","VideoInputChannels":1}}}}}}"#
        );
        let mut out = Vec::new();
        out.extend_from_slice(&32u32.to_le_bytes());
        out.extend_from_slice(b"DHIP");
        out.extend_from_slice(&[0; 8]);
        out.extend_from_slice(&(body.len() as u64).to_le_bytes());
        out.extend_from_slice(&(body.len() as u64).to_le_bytes());
        out.extend_from_slice(body.as_bytes());
        out.push(0);
        out
    }

    #[test]
    fn the_probe_is_the_header_then_the_search() {
        let p = probe();
        assert_eq!(&p[..4], &[32, 0, 0, 0]);
        assert_eq!(&p[4..8], b"DHIP", "the magic as bytes, not a packed integer (PIHD)");
        assert_eq!(&p[8..16], &[0; 8]);
        let len = u64::from_le_bytes(p[16..24].try_into().unwrap());
        assert_eq!(len, u64::from_le_bytes(p[24..32].try_into().unwrap()));
        assert_eq!(len as usize, p.len() - 32);
        assert!(std::str::from_utf8(&p[32..]).unwrap().contains("DHDiscover.search"));
        assert_eq!(parse(&p), None, "our own probe isn't a device");
    }

    #[test]
    fn a_camera_and_a_recorder() {
        let cam = parse(&reply("IPC", "IPC-HDW2431T-AS-S2", "Dahua", 0)).unwrap();
        assert_eq!(cam.model.as_deref(), Some("IPC-HDW2431T-AS-S2"));
        assert_eq!(cam.ip.as_deref(), Some("192.0.2.100"));
        assert_eq!(cam.mac.as_deref(), Some("3c:ef:8c:00:00:00"));
        assert_eq!(cam.http_port, Some(80));
        assert!(!cam.is_recorder() && !cam.is_doorbell());
        assert!(!format!("{cam:?}").contains("PAZ"), "the serial isn't kept");
        let nvr = parse(&reply("NVR", "DHI-NVR4108HS-8P-4KS2", "Dahua", 8)).unwrap();
        assert!(nvr.is_recorder());
        assert_eq!(nvr.remote_channels, Some(8));
        let vto = parse(&reply("VTO", "VTO2202F-P", "Dahua", 0)).unwrap();
        assert!(vto.is_doorbell());
        let amcrest = parse(&reply("IPC", "IP4M-1041B", "Amcrest", 0)).unwrap();
        assert_eq!(amcrest.vendor.as_deref(), Some("Amcrest"));
    }

    #[test]
    fn replies_without_a_device_are_nothing() {
        assert_eq!(parse(b"no json"), None);
        assert_eq!(parse(br#"{"params":{}}"#), None);
        assert_eq!(parse(br#"{"params":{"deviceInfo":{"HttpPort":80}}}"#), None);
    }
}
