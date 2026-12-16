//! The accessory database (`GET /accessories`): accessories (`aid`), their
//! services and characteristics (`iid`, a type UUID, a value). Types come
//! short (`"110"`) or as Apple's full UUIDs
//! (`"00000110-0000-1000-8000-0026BB765291"`); both read as the short one.

use serde::Deserialize;
use serde_json::Value;

/// Apple's service types the driver uses.
pub mod service {
    pub const ACCESSORY_INFORMATION: u32 = 0x3e;
    pub const MOTION_SENSOR: u32 = 0x85;
    pub const BATTERY: u32 = 0x96;
    pub const RTP_STREAM_MANAGEMENT: u32 = 0x110;
    pub const MICROPHONE: u32 = 0x112;
    pub const SPEAKER: u32 = 0x113;
    pub const DOORBELL: u32 = 0x121;
}

/// Apple's characteristic types the driver uses.
pub mod characteristic {
    pub const MANUFACTURER: u32 = 0x20;
    pub const MODEL: u32 = 0x21;
    pub const NAME: u32 = 0x23;
    pub const SERIAL_NUMBER: u32 = 0x30;
    pub const FIRMWARE_REVISION: u32 = 0x52;
    pub const MOTION_DETECTED: u32 = 0x22;
    pub const PROGRAMMABLE_SWITCH_EVENT: u32 = 0x73;
    pub const STREAMING_STATUS: u32 = 0x120;
    pub const SUPPORTED_VIDEO_CONFIG: u32 = 0x114;
    pub const SUPPORTED_AUDIO_CONFIG: u32 = 0x115;
    pub const SUPPORTED_RTP_CONFIG: u32 = 0x116;
    pub const SELECTED_RTP_STREAM_CONFIG: u32 = 0x117;
    pub const SETUP_ENDPOINTS: u32 = 0x118;
}

/// Apple's base UUID's tail: `0000XXXX-0000-1000-8000-0026BB765291`.
const APPLE_SUFFIX: &str = "-0000-1000-8000-0026BB765291";

/// A type as a number: Apple's short form; `None` for a vendor's own UUID.
pub fn short_type(t: &str) -> Option<u32> {
    let t = t.trim();
    let short = match t.len() {
        1..=8 => t,
        36 if t[8..].eq_ignore_ascii_case(APPLE_SUFFIX) => &t[..8],
        _ => return None,
    };
    u32::from_str_radix(short, 16).ok()
}

/// `0x110` in the full form (what the fake writes).
pub fn full_type(t: u32) -> String {
    format!("{t:08X}{APPLE_SUFFIX}")
}

#[derive(Debug, Clone, Deserialize)]
pub struct Database {
    pub accessories: Vec<Accessory>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Accessory {
    pub aid: u64,
    pub services: Vec<Service>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Service {
    #[serde(rename = "type")]
    pub kind: String,
    pub iid: u64,
    #[serde(default)]
    pub characteristics: Vec<Characteristic>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Characteristic {
    #[serde(rename = "type")]
    pub kind: String,
    pub iid: u64,
    #[serde(default)]
    pub value: Option<Value>,
    #[serde(default)]
    pub perms: Vec<String>,
    #[serde(default)]
    pub format: Option<String>,
}

impl Database {
    pub fn parse(body: &[u8]) -> Result<Self, String> {
        serde_json::from_slice(body).map_err(|e| format!("the accessory database: {e}"))
    }

    pub fn accessory(&self, aid: u64) -> Option<&Accessory> {
        self.accessories.iter().find(|a| a.aid == aid)
    }

    /// The accessories that are cameras (they have a stream management
    /// service), in `aid` order.
    pub fn cameras(&self) -> Vec<&Accessory> {
        let mut c: Vec<&Accessory> = self.accessories.iter().filter(|a| a.is_camera()).collect();
        c.sort_by_key(|a| a.aid);
        c
    }
}

impl Accessory {
    pub fn services_of(&self, kind: u32) -> impl Iterator<Item = &Service> {
        self.services.iter().filter(move |s| short_type(&s.kind) == Some(kind))
    }

    pub fn service(&self, kind: u32) -> Option<&Service> {
        self.services_of(kind).next()
    }

    pub fn is_camera(&self) -> bool {
        self.service(service::RTP_STREAM_MANAGEMENT).is_some()
    }

    /// A string from its information service.
    pub fn info(&self, kind: u32) -> Option<String> {
        self.service(service::ACCESSORY_INFORMATION)?
            .characteristic(kind)?
            .value
            .as_ref()?
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    }

    pub fn name(&self) -> Option<String> {
        self.info(characteristic::NAME)
    }

    /// `Manufacturer Model`, or whichever it has (the model alone when it
    /// already names the maker).
    pub fn model(&self) -> Option<String> {
        let maker = self.info(characteristic::MANUFACTURER);
        let model = self.info(characteristic::MODEL);
        match (maker, model) {
            (Some(a), Some(m)) if m.to_lowercase().contains(&a.to_lowercase()) => Some(m),
            (Some(a), Some(m)) => Some(format!("{a} {m}")),
            (a, m) => m.or(a),
        }
    }

    /// The characteristic `kind` of its first service `service`.
    pub fn characteristic(&self, service: u32, kind: u32) -> Option<&Characteristic> {
        self.service(service)?.characteristic(kind)
    }
}

impl Service {
    pub fn characteristic(&self, kind: u32) -> Option<&Characteristic> {
        self.characteristics.iter().find(|c| short_type(&c.kind) == Some(kind))
    }

    /// The `iid` of characteristic `kind`.
    pub fn iid(&self, kind: u32) -> Option<u64> {
        self.characteristic(kind).map(|c| c.iid)
    }
}

impl Characteristic {
    /// A TLV8 value (base64 in the JSON), decoded.
    pub fn tlv(&self) -> Option<Vec<u8>> {
        tlv_value(self.value.as_ref()?)
    }

    pub fn notifies(&self) -> bool {
        self.perms.iter().any(|p| p == "ev")
    }
}

/// A TLV8 characteristic's value from its JSON (base64).
pub fn tlv_value(v: &Value) -> Option<Vec<u8>> {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.decode(v.as_str()?.trim()).ok()
}

/// One characteristic's value as `GET /characteristics` or an event gives it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct CharValue {
    pub aid: u64,
    pub iid: u64,
    #[serde(default)]
    pub value: Option<Value>,
    #[serde(default)]
    pub status: Option<i64>,
}

#[derive(Debug, Clone, Deserialize)]
struct CharValues {
    characteristics: Vec<CharValue>,
}

/// The values in a `characteristics` body.
pub fn values(body: &[u8]) -> Result<Vec<CharValue>, String> {
    serde_json::from_slice::<CharValues>(body)
        .map(|v| v.characteristics)
        .map_err(|e| format!("characteristics: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_short_and_full() {
        assert_eq!(short_type("110"), Some(0x110));
        assert_eq!(short_type("3E"), Some(0x3e));
        assert_eq!(short_type("00000110-0000-1000-8000-0026BB765291"), Some(0x110));
        assert_eq!(short_type("00000110-0000-1000-8000-0026bb765291"), Some(0x110));
        assert_eq!(short_type("E863F10A-079E-48FF-8F27-9C2605A29F52"), None, "a vendor's own");
        assert_eq!(short_type(&full_type(0x121)), Some(0x121));
    }

    #[test]
    fn a_bridge_with_a_camera() {
        let db = Database::parse(
            br#"{"accessories":[
              {"aid":1,"services":[{"type":"3E","iid":1,"characteristics":[
                {"type":"23","iid":2,"value":"Base Station","perms":["pr"],"format":"string"},
                {"type":"20","iid":3,"value":"Arlo","perms":["pr"],"format":"string"},
                {"type":"21","iid":4,"value":"VMB4540","perms":["pr"],"format":"string"}]}]},
              {"aid":2,"services":[
                {"type":"0000003E-0000-1000-8000-0026BB765291","iid":1,"characteristics":[
                  {"type":"23","iid":2,"value":"Garden","perms":["pr"]},
                  {"type":"21","iid":4,"value":"Arlo Pro 3","perms":["pr"]}]},
                {"type":"110","iid":10,"characteristics":[{"type":"120","iid":11,"value":"AQEA","perms":["pr","ev"]}]},
                {"type":"85","iid":20,"characteristics":[{"type":"22","iid":21,"value":false,"perms":["pr","ev"]}]}]}]}"#,
        )
        .unwrap();
        let cams = db.cameras();
        assert_eq!(cams.len(), 1);
        let cam = cams[0];
        assert_eq!(cam.aid, 2);
        assert_eq!(cam.name().as_deref(), Some("Garden"));
        assert_eq!(cam.model().as_deref(), Some("Arlo Pro 3"));
        assert_eq!(db.accessory(1).unwrap().model().as_deref(), Some("Arlo VMB4540"));
        let status = cam
            .characteristic(service::RTP_STREAM_MANAGEMENT, characteristic::STREAMING_STATUS)
            .unwrap();
        assert_eq!(status.tlv(), Some(vec![1, 1, 0]));
        assert!(
            cam.characteristic(service::MOTION_SENSOR, characteristic::MOTION_DETECTED)
                .unwrap()
                .notifies()
        );
    }

    #[test]
    fn values_from_events() {
        let v = values(br#"{"characteristics":[{"aid":2,"iid":21,"value":true},{"aid":2,"iid":30,"status":-70402}]}"#).unwrap();
        assert_eq!(v[0].value, Some(Value::Bool(true)));
        assert_eq!(v[1].status, Some(-70402));
    }
}
