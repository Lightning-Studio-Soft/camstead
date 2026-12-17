//! The device service (`ver10/device`): who the camera is, and where its
//! other services live.

use crate::soap::{self, Client, DEVICE, SoapError};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeviceInfo {
    pub manufacturer: Option<String>,
    pub model: Option<String>,
    pub firmware: Option<String>,
    pub serial: Option<String>,
}

/// The services' addresses from `GetCapabilities`, completed by
/// `GetServices` (Media 2 is only listed there).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Services {
    pub media: Option<String>,
    /// Media 2 (`ver20/media`): Profile T cameras, H.265 encoders.
    pub media2: Option<String>,
    pub ptz: Option<String>,
    pub events: Option<String>,
    /// The camera says it hands out events through a pull point
    /// (WS-BaseNotification with PullPoint, the way that works behind
    /// NAT). Some say no and do anyway (Axis, Bosch): the driver tries.
    pub pull_point: bool,
}

impl Services {
    /// Fills what `GetCapabilities` left out from `GetServices`.
    pub fn complete(&mut self, listed: &[(String, String)]) {
        for (namespace, addr) in listed {
            let slot = match namespace.trim_end_matches('/') {
                soap::MEDIA => &mut self.media,
                soap::MEDIA2 => &mut self.media2,
                soap::PTZ => &mut self.ptz,
                soap::EVENTS => &mut self.events,
                _ => continue,
            };
            if slot.is_none() {
                *slot = Some(addr.clone());
            }
        }
    }
}

/// `(namespace, address)` for each service in a `GetServicesResponse`.
pub fn parse_services(xml: &str) -> Result<Vec<(String, String)>, SoapError> {
    let doc = soap::parse(xml)?;
    Ok(soap::find_all(doc.root(), "Service")
        .filter_map(|s| {
            let ns = s
                .children()
                .find(|n| n.is_element() && n.tag_name().name() == "Namespace")?
                .text()?
                .trim();
            let addr = s
                .children()
                .find(|n| n.is_element() && n.tag_name().name() == "XAddr")?
                .text()?
                .trim();
            Some((ns.to_string(), addr.to_string()))
        })
        .collect())
}

pub fn parse_device_info(xml: &str) -> Result<DeviceInfo, SoapError> {
    let doc = soap::parse(xml)?;
    let r = doc.root();
    let get = |name: &str| soap::text(r, name).map(str::to_string);
    Ok(DeviceInfo {
        manufacturer: get("Manufacturer"),
        model: get("Model"),
        firmware: get("FirmwareVersion"),
        serial: get("SerialNumber"),
    })
}

pub fn parse_capabilities(xml: &str) -> Result<Services, SoapError> {
    let doc = soap::parse(xml)?;
    let caps = soap::find(doc.root(), "Capabilities").ok_or_else(|| SoapError::Invalid("no Capabilities".into()))?;
    // Each service is a direct child of Capabilities with its own XAddr.
    let addr = |name: &str| {
        caps.children()
            .find(|n| n.is_element() && n.tag_name().name() == name)
            .and_then(|n| soap::text(n, "XAddr"))
            .map(str::to_string)
    };
    let pull_point = soap::text(caps, "WSPullPointSupport").is_some_and(|t| t == "true" || t == "1");
    Ok(Services {
        media: addr("Media"),
        media2: None,
        ptz: addr("PTZ"),
        events: addr("Events"),
        pull_point,
    })
}

pub fn info_body() -> String {
    format!("<GetDeviceInformation xmlns=\"{DEVICE}\"/>")
}

pub async fn info(client: &Client, device: &str) -> Result<DeviceInfo, SoapError> {
    parse_device_info(&client.call(device, &info_body()).await?)
}

/// `GetCapabilities`, then `GetServices` for what it leaves out (Media 2).
/// Either may be missing: a Profile T device can drop the first, an older
/// one doesn't have the second.
pub async fn services(client: &Client, device: &str) -> Result<Services, SoapError> {
    let body = format!("<GetCapabilities xmlns=\"{DEVICE}\"><Category>All</Category></GetCapabilities>");
    let caps = client.call(device, &body).await.and_then(|xml| parse_capabilities(&xml));
    let listed = client
        .call(
            device,
            &format!("<GetServices xmlns=\"{DEVICE}\"><IncludeCapability>false</IncludeCapability></GetServices>"),
        )
        .await
        .and_then(|xml| parse_services(&xml));
    let (mut services, listed) = match (caps, listed) {
        (Ok(s), listed) => (s, listed.unwrap_or_default()),
        (Err(SoapError::NotAuthorized), _) => return Err(SoapError::NotAuthorized),
        (Err(_), Ok(listed)) => (Services::default(), listed),
        (Err(e), Err(_)) => return Err(e),
    };
    services.complete(&listed);
    Ok(services)
}

/// A service address on the camera, made to point at `host` (some cameras
/// answer with an address the hub can't reach, behind NAT or a second
/// interface): the camera's port and path, the host the hub reached.
pub fn rehome(url: &str, host: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.to_string();
    };
    let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let authority = authority.rsplit_once('@').map_or(authority, |(_, a)| a);
    let port = authority
        .rsplit_once(':')
        .filter(|(h, _)| !h.ends_with(']') || h.starts_with('['))
        .map(|(_, p)| p)
        .filter(|p| p.parse::<u16>().is_ok());
    match port {
        Some(p) => format!("{scheme}://{host}:{p}{path}"),
        None => format!("{scheme}://{host}{path}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shape of the test E1 Pro's answers (fw 3.1.0.4417); serial and
    /// hardware id are made up.
    const INFO: &str = r#"<?xml version="1.0" encoding="UTF-8"?><SOAP-ENV:Envelope xmlns:SOAP-ENV="http://www.w3.org/2003/05/soap-envelope" xmlns:tds="http://www.onvif.org/ver10/device/wsdl"><SOAP-ENV:Body><tds:GetDeviceInformationResponse><tds:Manufacturer>REOLINK</tds:Manufacturer><tds:Model>E1 Pro</tds:Model><tds:FirmwareVersion>v3.1.0.4417_2412122130</tds:FirmwareVersion><tds:SerialNumber>000000000000</tds:SerialNumber><tds:HardwareId>IPC_000</tds:HardwareId></tds:GetDeviceInformationResponse></SOAP-ENV:Body></SOAP-ENV:Envelope>"#;

    const CAPS: &str = r#"<?xml version="1.0" encoding="UTF-8"?><SOAP-ENV:Envelope xmlns:SOAP-ENV="http://www.w3.org/2003/05/soap-envelope" xmlns:tds="http://www.onvif.org/ver10/device/wsdl" xmlns:tt="http://www.onvif.org/ver10/schema"><SOAP-ENV:Body><tds:GetCapabilitiesResponse><tds:Capabilities><tt:Analytics><tt:XAddr>http://192.0.2.157:8000/onvif/analytics_service</tt:XAddr></tt:Analytics><tt:Device><tt:XAddr>http://192.0.2.157:8000/onvif/device_service</tt:XAddr></tt:Device><tt:Events><tt:XAddr>http://192.0.2.157:8000/onvif/event_service</tt:XAddr><tt:WSSubscriptionPolicySupport>true</tt:WSSubscriptionPolicySupport><tt:WSPullPointSupport>true</tt:WSPullPointSupport><tt:WSPausableSubscriptionManagerInterfaceSupport>false</tt:WSPausableSubscriptionManagerInterfaceSupport></tt:Events><tt:Imaging><tt:XAddr>http://192.0.2.157:8000/onvif/imaging_service</tt:XAddr></tt:Imaging><tt:Media><tt:XAddr>http://192.0.2.157:8000/onvif/media_service</tt:XAddr></tt:Media><tt:PTZ><tt:XAddr>http://192.0.2.157:8000/onvif/ptz_service</tt:XAddr></tt:PTZ></tds:Capabilities></tds:GetCapabilitiesResponse></SOAP-ENV:Body></SOAP-ENV:Envelope>"#;

    #[test]
    fn who_the_camera_is_and_where_its_services_are() {
        let info = parse_device_info(INFO).unwrap();
        assert_eq!(info.manufacturer.as_deref(), Some("REOLINK"));
        assert_eq!(info.model.as_deref(), Some("E1 Pro"));
        assert_eq!(info.firmware.as_deref(), Some("v3.1.0.4417_2412122130"));
        let s = parse_capabilities(CAPS).unwrap();
        assert_eq!(s.media.as_deref(), Some("http://192.0.2.157:8000/onvif/media_service"));
        assert_eq!(s.ptz.as_deref(), Some("http://192.0.2.157:8000/onvif/ptz_service"));
        assert_eq!(s.events.as_deref(), Some("http://192.0.2.157:8000/onvif/event_service"));
        assert!(s.pull_point);
        // No PTZ, no events: none.
        let fixed = CAPS
            .replace(
                "<tt:PTZ><tt:XAddr>http://192.0.2.157:8000/onvif/ptz_service</tt:XAddr></tt:PTZ>",
                "",
            )
            .replace("<tt:WSPullPointSupport>true", "<tt:WSPullPointSupport>false");
        let s = parse_capabilities(&fixed).unwrap();
        assert_eq!(s.ptz, None);
        assert!(!s.pull_point);
    }

    /// ONVIF Core's `GetServicesResponse` shape (a Profile T camera): Media
    /// 2 is only here.
    const SERVICES: &str = r#"<?xml version="1.0" encoding="UTF-8"?><env:Envelope xmlns:env="http://www.w3.org/2003/05/soap-envelope" xmlns:tds="http://www.onvif.org/ver10/device/wsdl"><env:Body><tds:GetServicesResponse><tds:Service><tds:Namespace>http://www.onvif.org/ver10/device/wsdl</tds:Namespace><tds:XAddr>http://192.0.2.10/onvif/device_service</tds:XAddr><tds:Version><tt:Major xmlns:tt="http://www.onvif.org/ver10/schema">21</tt:Major><tt:Minor xmlns:tt="http://www.onvif.org/ver10/schema">12</tt:Minor></tds:Version></tds:Service><tds:Service><tds:Namespace>http://www.onvif.org/ver20/media/wsdl</tds:Namespace><tds:XAddr>http://192.0.2.10/onvif/Media2</tds:XAddr></tds:Service><tds:Service><tds:Namespace>http://www.onvif.org/ver10/events/wsdl</tds:Namespace><tds:XAddr>http://192.0.2.10/onvif/Events</tds:XAddr></tds:Service><tds:Service><tds:Namespace>http://www.onvif.org/ver20/ptz/wsdl</tds:Namespace><tds:XAddr>http://192.0.2.10/onvif/PTZ</tds:XAddr></tds:Service></tds:GetServicesResponse></env:Body></env:Envelope>"#;

    #[test]
    fn media_2_comes_from_the_service_list() {
        let listed = parse_services(SERVICES).unwrap();
        assert_eq!(listed.len(), 4);
        let mut s = parse_capabilities(CAPS).unwrap();
        s.complete(&listed);
        // What GetCapabilities named stays; Media 2 is added.
        assert_eq!(s.media.as_deref(), Some("http://192.0.2.157:8000/onvif/media_service"));
        assert_eq!(s.media2.as_deref(), Some("http://192.0.2.10/onvif/Media2"));
        // No GetCapabilities at all: everything from the list.
        let mut bare = Services::default();
        bare.complete(&listed);
        assert_eq!(bare.media, None);
        assert_eq!(bare.events.as_deref(), Some("http://192.0.2.10/onvif/Events"));
        assert_eq!(bare.ptz.as_deref(), Some("http://192.0.2.10/onvif/PTZ"));
    }

    #[test]
    fn service_addresses_point_at_the_host_the_hub_reached() {
        assert_eq!(
            rehome("http://10.8.0.5:8000/onvif/media_service", "192.0.2.157"),
            "http://192.0.2.157:8000/onvif/media_service"
        );
        assert_eq!(rehome("http://cam.local/onvif/ptz", "192.168.1.9"), "http://192.168.1.9/onvif/ptz");
        assert_eq!(rehome("http://u:p@10.0.0.1:80/x", "10.0.0.2"), "http://10.0.0.2:80/x");
        assert_eq!(rehome("garbage", "h"), "garbage");
    }
}
