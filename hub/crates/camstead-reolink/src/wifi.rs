//! The camera's Wi-Fi over the HTTPS API (`camstead_core::wifi`, ADR 0045):
//! `GetWifi` (the network it joins), `GetWifiSignal` (its level),
//! `GetLocalLink`'s `activeLink` (Wi-Fi or cable), `ScanWifi` (the networks
//! it sees), `TestWifi` (it tries one without keeping it) and `SetWifi`.
//!
//! Command names and shapes: Reolink's "Camera HTTP API User Guide" v8
//! (3.3.21 to 3.3.25), and the E1 Pro's (fw 3.1.0.4417) `GetWifi`,
//! `GetWifiSignal` and `GetAbility` as read on 2026-10-05
//! (docs/qa/2026-10-05-reolink-parity): `GetWifi` also has `freq`,
//! `freqPolicy` and `protocol`, its level was 4, and its abilities `wifi`
//! and `wifiTest` ver 1. reolink_aio (https://github.com/starkillerOG/reolink_aio,
//! MIT License, Copyright (c) 2021 starkillerOG) reads the same signal two
//! ways: `GetWifiSignal`'s level and Baichuan 115's dBm (`wifi_signal` in
//! `baichuan::client`); it has no Wi-Fi writes. Nothing here was run
//! against a real camera (2026-10-18).
//!
//! `freq` is read as the band (1: 2.4 GHz, 2: 5 GHz; 0, a reset camera's,
//! none). Neither the guide nor reolink_aio name it: an inference, not yet
//! checked on a camera whose band is known.
//!
//! `GetWifi` answers its password masked. It is never read, and the one a
//! switch sends is never logged: the logs name neither it nor the network.

use std::time::Duration;

use camstead_core::driver::DriverError;
use camstead_core::wifi::{BARS_MAX, CameraWifi, Link, WifiBand, WifiNetwork, WifiNetworks, WifiSignal};
use serde_json::{Value, json};
use tracing::info;

use crate::camera::Abilities;
use crate::http::HttpApi;
use crate::settings::safe_error;

/// A test makes the camera try another network: it may leave its own for a
/// while before it answers.
const TEST_WAIT: Duration = Duration::from_secs(60);
/// A scan takes the camera a few seconds.
const SCAN_WAIT: Duration = Duration::from_secs(30);
/// The camera may leave its network before it answers a switch.
const SET_WAIT: Duration = Duration::from_secs(10);

/// What a level means: 0 to 4 bars as the camera counts them (the guide's
/// `ScanWifi` scale). A negative value is dBm; anything else (the guide's
/// example 100, Baichuan's mark for a cable) isn't a Wi-Fi signal.
fn bars_of(raw: i64) -> Option<u8> {
    match raw {
        0..=4 => u8::try_from(raw).ok(),
        r if r < 0 => Some(WifiSignal::bars_of_dbm(r)),
        _ => None,
    }
}

fn link_of(link: Option<&Value>) -> Option<Link> {
    let l = link?["value"]["LocalLink"]["activeLink"].as_str()?;
    if l.eq_ignore_ascii_case("lan") {
        Some(Link::Lan)
    } else if l.to_ascii_lowercase().replace('-', "").contains("wifi") {
        Some(Link::Wifi)
    } else {
        None
    }
}

/// The camera's Wi-Fi from its replies (full ones, `value` inside):
/// `GetWifi`, then what may be missing: `GetLocalLink`, `GetWifiSignal`,
/// `GetAbility`, and Baichuan's dBm.
pub(crate) fn parse(
    wifi: &Value,
    link: Option<&Value>,
    signal: Option<&Value>,
    ability: Option<&Value>,
    dbm: Option<i64>,
) -> Option<CameraWifi> {
    let w = wifi["value"]["Wifi"].as_object()?;
    let ssid = w.get("ssid").and_then(Value::as_str).unwrap_or("").to_string();
    let link = link_of(link);
    let band = match w.get("freq").and_then(Value::as_i64) {
        Some(1) => Some(WifiBand::Ghz2_4),
        Some(2) => Some(WifiBand::Ghz5),
        _ => None,
    };
    // A strength on cable means nothing; Baichuan's 100 is its "wired".
    let dbm = dbm.filter(|d| *d < 0);
    let raw = signal.and_then(|s| s["value"]["wifiSignal"].as_i64());
    let signal = if link == Some(Link::Lan) || ssid.is_empty() {
        None
    } else {
        match (raw, dbm) {
            (Some(raw), _) => bars_of(raw)
                .or_else(|| dbm.map(WifiSignal::bars_of_dbm))
                .map(|bars| WifiSignal { bars, raw, dbm }),
            (None, Some(d)) => Some(WifiSignal {
                bars: WifiSignal::bars_of_dbm(d),
                raw: d,
                dbm: Some(d),
            }),
            (None, None) => None,
        }
    };
    let ab = ability.map(Abilities::camera);
    let ver = |key: &str| ab.as_ref().map(|a| a.ver(key)).unwrap_or(0);
    Some(
        CameraWifi {
            revision: String::new(),
            link,
            ssid,
            signal,
            band: if link == Some(Link::Lan) { None } else { band },
            can_test: ver("wifiTest") > 0,
            // ScanWifi comes with the Wi-Fi commands (the guide has no
            // ability of its own for it).
            can_scan: ver("wifi") > 0,
            change: None,
        }
        .sealed(),
    )
}

pub async fn get(http: &HttpApi, login: &str, dbm: Option<i64>) -> Result<CameraWifi, DriverError> {
    let cmds = [
        ("GetWifi", 0, json!({})),
        ("GetLocalLink", 0, json!({})),
        ("GetWifiSignal", 0, json!({})),
        ("GetAbility", 0, json!({ "User": { "userName": login } })),
    ];
    let mut replies = http.batch(&cmds).await.map_err(safe_error)?.into_iter();
    let wifi = replies
        .next()
        .ok_or_else(|| DriverError::Unsupported("Wi-Fi settings".into()))?
        .map_err(safe_error)?;
    let mut optional = || replies.next().and_then(Result::ok);
    let (link, signal, ability) = (optional(), optional(), optional());
    let ability = ability.map(|a| a["value"].clone());
    parse(&wifi, link.as_ref(), signal.as_ref(), ability.as_ref(), dbm).ok_or_else(|| DriverError::Unsupported("Wi-Fi settings".into()))
}

/// `ScanWifi`'s `value`: each network's name, level (1 to 4) and `bencrypt`.
pub(crate) fn parse_scan(value: &Value) -> WifiNetworks {
    let seen = value["Wifi"].as_array().into_iter().flatten().filter_map(|n| {
        let ssid = n["ssid"].as_str()?.to_string();
        let bars = n["signal"].as_i64().and_then(bars_of).unwrap_or(0).min(BARS_MAX);
        // A camera that doesn't say: secured (a password field is offered).
        let secured = n["bencrypt"].as_i64().is_none_or(|e| e != 0);
        Some(WifiNetwork { ssid, bars, secured })
    });
    WifiNetworks::from_seen(seen)
}

pub async fn scan(http: &HttpApi) -> Result<WifiNetworks, DriverError> {
    let value = http.cmd_within("ScanWifi", 0, json!({}), SCAN_WAIT).await.map_err(safe_error)?;
    Ok(parse_scan(&value))
}

fn wifi_param(ssid: &str, password: &str) -> Value {
    json!({ "Wifi": { "ssid": ssid, "password": password } })
}

/// `TestWifi`: `rspCode` 200 is a network it joined; `-100` ("test failed",
/// the guide's code for Email, FTP and Wi-Fi tests) one it couldn't.
pub async fn test(http: &HttpApi, ssid: &str, password: &str) -> Result<bool, DriverError> {
    info!("the camera tests a Wi-Fi network");
    match http.cmd_within("TestWifi", 0, wifi_param(ssid, password), TEST_WAIT).await {
        Ok(v) => Ok(v["rspCode"].as_i64().is_none_or(|c| c == 200)),
        Err(crate::Error::Api { code: -100, .. }) => Ok(false),
        Err(crate::Error::Api { code: -9 | -26 | -17, .. }) => Err(DriverError::Unsupported("a Wi-Fi test".into())),
        Err(crate::Error::Api { code, .. }) if code != -6 => Err(DriverError::InvalidSetting("the camera refused it".into())),
        Err(e) => {
            info!("no answer to the Wi-Fi test ({e})");
            Err(DriverError::Offline("the camera didn't answer the test".into()))
        }
    }
}

/// `SetWifi`: the camera leaves its network for this one. A lost answer is
/// `Offline` (it may have taken it).
pub async fn set(http: &HttpApi, ssid: &str, password: &str) -> Result<(), DriverError> {
    info!("camera Wi-Fi written; it leaves its network");
    match http.cmd_within("SetWifi", 0, wifi_param(ssid, password), SET_WAIT).await {
        Ok(v) if v["rspCode"].as_i64().is_none_or(|c| c == 200) => Ok(()),
        Ok(_) => Err(DriverError::InvalidSetting("the camera refused it".into())),
        Err(crate::Error::Api { code: -9 | -26 | -17, .. }) => Err(DriverError::Unsupported("Wi-Fi settings".into())),
        Err(crate::Error::Api { code, .. }) if code != -6 => Err(DriverError::InvalidSetting("the camera refused it".into())),
        Err(_) => {
            info!("no answer to the Wi-Fi change; following the camera");
            Err(DriverError::Offline("no answer to the Wi-Fi change".into()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The E1 Pro's `GetWifi` (fw 3.1.0.4417, 2026-10-05), its name made up
    /// and its password masked as it answers it.
    fn wifi_reply(ssid: &str, freq: i64) -> Value {
        json!({"cmd":"GetWifi","code":0,
               "initial":{"Wifi":{"freq":0,"freqPolicy":1,"password":"","protocol":0,"ssid":""}},
               "range":{"Wifi":{"password":{"maxLen":127},"ssid":{"maxLen":127}}},
               "value":{"Wifi":{"freq":freq,"freqPolicy":1,"password":"***********","protocol":3,"ssid":ssid}}})
    }

    fn link_reply(active: &str) -> Value {
        json!({"cmd":"GetLocalLink","code":0,"value":{"LocalLink":{"activeLink":active,"dns":{"auto":1},"mac":"02:00:00:00:00:01",
               "static":{"gateway":"192.168.1.1","ip":"192.168.1.157","mask":"255.255.255.0"},"type":"DHCP"}}})
    }

    fn signal_reply(level: i64) -> Value {
        json!({"cmd":"GetWifiSignal","code":0,"initial":{"wifiSignal":level},"range":{"wifiSignal":{"max":255,"min":0}},"value":{"wifiSignal":level}})
    }

    fn ability() -> Value {
        json!({"Ability":{"wifi":{"permit":6,"ver":1},"wifiTest":{"permit":6,"ver":1},"localLink":{"permit":6,"ver":1},
               "supportWiFiFreqPolicy":{"permit":6,"ver":1}}})
    }

    #[test]
    fn reads_the_e1_pros_wifi() {
        let w = parse(
            &wifi_reply("Home-Network-5G", 2),
            Some(&link_reply("Wifi")),
            Some(&signal_reply(4)),
            Some(&ability()),
            Some(-29),
        )
        .unwrap();
        assert_eq!(
            (w.link, w.ssid.as_str(), w.band),
            (Some(Link::Wifi), "Home-Network-5G", Some(WifiBand::Ghz5))
        );
        assert_eq!(
            w.signal,
            Some(WifiSignal {
                bars: 4,
                raw: 4,
                dbm: Some(-29)
            })
        );
        assert!(w.can_test && w.can_scan);
        assert!(!w.revision.is_empty());
        // The masked password never reaches the API type.
        assert!(!serde_json::to_string(&w).unwrap().contains("***"));
    }

    #[test]
    fn what_a_camera_leaves_out_is_left_out() {
        // A reset camera: no network, no band, no signal.
        let reset = parse(&wifi_reply("", 0), Some(&link_reply("Wifi")), Some(&signal_reply(0)), None, None).unwrap();
        assert_eq!((reset.ssid.as_str(), reset.band, reset.signal), ("", None, None));
        assert!(!reset.can_test && !reset.can_scan);
        // On its cable: no signal or band, whatever it says.
        let wired = parse(
            &wifi_reply("Home", 1),
            Some(&link_reply("LAN")),
            Some(&signal_reply(100)),
            Some(&ability()),
            Some(100),
        )
        .unwrap();
        assert_eq!((wired.link, wired.signal, wired.band), (Some(Link::Lan), None, None));
        // Only Baichuan's dBm, or a level it can't place.
        let only_dbm = parse(&wifi_reply("Home", 1), Some(&link_reply("Wifi")), None, None, Some(-71)).unwrap();
        assert_eq!(
            only_dbm.signal,
            Some(WifiSignal {
                bars: 2,
                raw: -71,
                dbm: Some(-71)
            })
        );
        assert_eq!(only_dbm.band, Some(WifiBand::Ghz2_4));
        let odd = parse(&wifi_reply("Home", 9), None, Some(&signal_reply(100)), None, None).unwrap();
        assert_eq!((odd.link, odd.signal, odd.band), (None, None, None));
        // Not a Wi-Fi reply at all.
        assert!(parse(&json!({"value":{}}), None, None, None, None).is_none());
    }

    #[test]
    fn a_scan_lists_names_bars_and_whether_they_ask_for_a_password() {
        // The guide's shape (3.3.24), names made up.
        let value = json!({"Wifi":[
            {"bencrypt":1,"signal":2,"ssid":"Neighbour"},
            {"bencrypt":1,"signal":4,"ssid":"Home"},
            {"bencrypt":0,"signal":3,"ssid":"Cafe"},
            {"bencrypt":1,"signal":4,"ssid":""},
            {"signal":1,"ssid":"Quiet"}
        ]});
        let list = parse_scan(&value);
        let got: Vec<(&str, u8, bool)> = list.networks.iter().map(|n| (n.ssid.as_str(), n.bars, n.secured)).collect();
        assert_eq!(
            got,
            [("Home", 4, true), ("Cafe", 3, false), ("Neighbour", 2, true), ("Quiet", 1, true)]
        );
        assert!(parse_scan(&json!({})).networks.is_empty());
    }

    #[test]
    fn writes_carry_the_name_and_password_and_nothing_else() {
        assert_eq!(
            wifi_param("Home", "pass word 1"),
            json!({ "Wifi": { "ssid": "Home", "password": "pass word 1" } })
        );
    }
}
