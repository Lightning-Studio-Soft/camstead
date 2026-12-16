//! The account's device records (`get_devs_list`): which station answers
//! at the owner's address, and its cameras. Classification and station
//! resolution follow eufy-sdk's `model/classify.ts` and
//! `transport/p2p/station-channels.ts` (Apache-2.0; see `NOTICE`).

use camstead_core::api::{Capabilities, DeviceChannel, DeviceChannels, DeviceKind};
use camstead_core::driver::{DriverError, MakerCloudError};
use serde_json::Value;

use crate::driver::MAKER;

/// The param a battery camera reports its level in.
const BATTERY_PARAM: i64 = 1101;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Station {
    pub sn: String,
    pub did: String,
    pub name: String,
    pub model: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Camera {
    pub sn: String,
    pub name: String,
    pub model: Option<String>,
    pub firmware: Option<String>,
    /// Its channel on its station (0 for a camera on its own).
    pub channel: u8,
    /// It rides a HomeBase's session.
    pub home_base: bool,
    /// The station admin's user id (live starts carry it).
    pub admin: Option<String>,
    pub battery: bool,
}

fn s(r: &Value, k: &str) -> Option<String> {
    let nested = r.get("deviceParams").and_then(|p| p.get(k)).and_then(Value::as_str);
    nested
        .or_else(|| r.get(k).and_then(Value::as_str))
        .filter(|v| !v.is_empty())
        .map(str::to_string)
}

fn sn(r: &Value) -> String {
    s(r, "device_sn").unwrap_or_default()
}

/// The station a record's traffic goes through: its parent, its own
/// `station_sn`, or itself.
fn station_of(r: &Value) -> String {
    let own = sn(r);
    match (s(r, "parent_sn"), s(r, "station_sn")) {
        (Some(p), _) if p != own => p,
        (_, Some(st)) => st,
        _ => own,
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Kind {
    Station,
    Camera,
    Other,
}

fn kind(r: &Value) -> Kind {
    if let Some(t) = r.get("device_type").and_then(Value::as_i64) {
        if [0, 18, 25, 27, 28, 300, 301].contains(&t) {
            return Kind::Station;
        }
        // Sensors, keypads, trackers.
        if [2, 10, 11, 20, 21, 22, 123, 126, 127, 157, 159].contains(&t) {
            return Kind::Other;
        }
    }
    let model = s(r, "device_model").unwrap_or_default().to_uppercase();
    let starts = |p: &str| model.starts_with(p);
    if [
        "T8000", "T8001", "T8002", "T8003", "T8004", "T8005", "T8006", "T8007", "T8008", "T8009", "T8010", "T8023", "T8025", "T8030",
        "T8N0", "T8E0", "T9000",
    ]
    .iter()
    .any(|p| starts(p))
    {
        return Kind::Station;
    }
    // Locks, safes, sensors, keypads, the clean line.
    if ["T85", "T74", "T89", "T87", "T1", "T2"].iter().any(|p| starts(p)) {
        return Kind::Other;
    }
    Kind::Camera
}

/// Every IPv4 address the record names: its params' (the freshest
/// evidence, self-reported), `local_ip`, `ip_addr`.
fn addresses(r: &Value) -> Vec<String> {
    let mut out: Vec<String> = r
        .get("params")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|p| p.get("param_value").and_then(Value::as_str))
        .filter(|v| v.parse::<std::net::Ipv4Addr>().is_ok())
        .map(str::to_string)
        .collect();
    out.extend(["local_ip", "ip_addr"].iter().filter_map(|k| s(r, k)));
    out
}

fn battery(r: &Value) -> bool {
    r.get("params")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .any(|p| p.get("param_type").and_then(Value::as_i64) == Some(BATTERY_PARAM))
}

fn admin(r: &Value) -> Option<String> {
    r.get("member")
        .and_then(|m| m.get("admin_user_id"))
        .and_then(Value::as_str)
        .filter(|v| !v.is_empty())
        .map(str::to_string)
}

fn camera(r: &Value, station: &str) -> Camera {
    let own = sn(r);
    Camera {
        name: s(r, "device_name")
            .or_else(|| s(r, "device_alias_name"))
            .unwrap_or_else(|| "eufy camera".into()),
        model: s(r, "device_model"),
        firmware: s(r, "main_sw_version"),
        channel: r
            .get("device_channel")
            .and_then(Value::as_u64)
            .and_then(|c| u8::try_from(c).ok())
            .unwrap_or(0),
        home_base: own != station,
        admin: admin(r),
        battery: battery(r),
        sn: own,
    }
}

/// The station that answers at `host` and the camera to add: the only
/// one it has, or the one on `channel`; several and none chosen answer
/// `choose_channel`.
pub fn find(devices: &[Value], host: &str, channel: Option<u8>) -> Result<(Station, Camera), DriverError> {
    let not_here = || DriverError::maker(MAKER, MakerCloudError::NotInAccount);
    let station = devices
        .iter()
        .filter(|r| s(r, "p2p_did").is_some())
        .filter(|r| station_of(r) == sn(r))
        .find(|r| addresses(r).iter().any(|a| a == host))
        .ok_or_else(not_here)?;
    let st_sn = sn(station);
    let mut cameras: Vec<Camera> = devices
        .iter()
        .filter(|r| kind(r) == Kind::Camera && station_of(r) == st_sn)
        .map(|r| camera(r, &st_sn))
        .collect();
    cameras.sort_by_key(|c| c.channel);
    let st = Station {
        sn: st_sn.clone(),
        did: s(station, "p2p_did").unwrap_or_default(),
        name: s(station, "device_name").unwrap_or_else(|| "eufy station".into()),
        model: s(station, "device_model"),
    };
    let chosen = match (cameras.len(), channel) {
        (0, _) => return Err(not_here()),
        (1, None) => cameras.remove(0),
        (_, Some(ch)) => cameras.into_iter().find(|c| c.channel == ch).ok_or_else(not_here)?,
        (_, None) => {
            return Err(DriverError::ChooseChannel(Box::new(DeviceChannels {
                kind: DeviceKind::Hub,
                name: st.name.clone(),
                model: st.model.clone(),
                channels: cameras
                    .iter()
                    .map(|c| DeviceChannel {
                        channel: c.channel,
                        name: c.name.clone(),
                        online: true,
                        model: c.model.clone(),
                        added: false,
                        capabilities: Capabilities::default(),
                    })
                    .collect(),
            })));
        }
    };
    Ok((st, chosen))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn list() -> Vec<Value> {
        vec![
            json!({"device_sn": "T8410FAKE00000001", "device_name": "Hall", "device_model": "T8410", "device_type": 31,
                   "p2p_did": "FAKEDID-000001-FAKEA", "ip_addr": "192.0.2.10", "member": {"admin_user_id": "admin-1"}}),
            json!({"device_sn": "T8010FAKE00000002", "device_name": "HomeBase", "device_model": "T8010", "device_type": 0,
                   "p2p_did": "FAKEDID-000002-FAKEB", "params": [{"param_type": 1176, "param_value": "192.0.2.20", "update_time": 5}]}),
            json!({"device_sn": "T8113FAKE00000003", "device_name": "Garden", "device_model": "T8113", "device_type": 14,
                   "parent_sn": "T8010FAKE00000002", "device_channel": 0, "params": [{"param_type": 1101, "param_value": "80"}]}),
            json!({"device_sn": "T8113FAKE00000004", "device_name": "Drive", "device_model": "T8113", "device_type": 14,
                   "parent_sn": "T8010FAKE00000002", "device_channel": 1}),
            json!({"device_sn": "T8900FAKE00000005", "device_name": "Door", "device_model": "T8900", "device_type": 2,
                   "parent_sn": "T8010FAKE00000002", "device_channel": 2}),
        ]
    }

    #[test]
    fn a_camera_on_its_own() {
        let (st, cam) = find(&list(), "192.0.2.10", None).unwrap();
        assert_eq!(st.did, "FAKEDID-000001-FAKEA");
        assert_eq!((cam.sn.as_str(), cam.home_base, cam.channel), ("T8410FAKE00000001", false, 0));
        assert_eq!(cam.admin.as_deref(), Some("admin-1"));
    }

    #[test]
    fn a_homebase_lists_its_cameras_not_its_sensors() {
        let Err(DriverError::ChooseChannel(d)) = find(&list(), "192.0.2.20", None) else {
            panic!()
        };
        assert_eq!(d.channels.iter().map(|c| c.channel).collect::<Vec<_>>(), vec![0, 1]);
        let (st, cam) = find(&list(), "192.0.2.20", Some(1)).unwrap();
        assert_eq!(
            (st.sn.as_str(), cam.name.as_str(), cam.home_base),
            ("T8010FAKE00000002", "Drive", true)
        );
        let (_, cam) = find(&list(), "192.0.2.20", Some(0)).unwrap();
        assert!(cam.battery);
        assert!(find(&list(), "192.0.2.20", Some(2)).is_err());
    }

    #[test]
    fn an_address_the_account_lacks() {
        assert_eq!(
            find(&list(), "192.0.2.99", None).err(),
            Some(DriverError::maker(MAKER, MakerCloudError::NotInAccount))
        );
    }
}
