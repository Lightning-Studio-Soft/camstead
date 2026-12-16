//! The camera's Wi-Fi (`contracts/hub-api.md` → "The camera's Wi-Fi";
//! ADR 0045): the network it's on, its signal and band, the networks it
//! sees, and a switch to another network.
//!
//! A switch takes the camera off the network the hub reaches it on. The
//! hub tests the network first where the camera can, then follows the
//! camera to wherever the new network puts it (by MAC and serial, as for a
//! new address: ADR 0041).
//!
//! The password is write-only. It goes to the camera and nowhere else: it
//! is never answered back, kept by the hub, logged ([`WifiChange`]'s
//! `Debug` leaves it out) or sent to the cloud.

use std::fmt;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::detection::revision;
use crate::driver::DriverError;

fn invalid(what: &str) -> DriverError {
    DriverError::InvalidSetting(what.into())
}

/// How the camera is connected now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Link {
    Wifi,
    /// A network cable.
    Lan,
}

/// The band it's on, where the camera says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WifiBand {
    #[serde(rename = "2.4GHz")]
    Ghz2_4,
    #[serde(rename = "5GHz")]
    Ghz5,
}

/// The most bars a signal has.
pub const BARS_MAX: u8 = 4;

/// The camera's signal on its network.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WifiSignal {
    /// 0 (none) to [`BARS_MAX`].
    pub bars: u8,
    /// What the camera reports, as it reports it (Reolink: its own level,
    /// `GetWifiSignal`).
    pub raw: i64,
    /// The strength in dBm, when the camera says (Reolink: Baichuan 115).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dbm: Option<i64>,
}

impl WifiSignal {
    /// Bars from a strength in dBm, for a camera that gives only that.
    pub fn bars_of_dbm(dbm: i64) -> u8 {
        match dbm {
            d if d >= -55 => 4,
            d if d >= -65 => 3,
            d if d >= -75 => 2,
            d if d >= -85 => 1,
            _ => 0,
        }
    }
}

/// A network the camera sees.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WifiNetwork {
    pub ssid: String,
    /// 0 to [`BARS_MAX`].
    pub bars: u8,
    /// It asks for a password.
    pub secured: bool,
}

/// `GET /v1/cameras/{id}/wifi/networks`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WifiNetworks {
    pub networks: Vec<WifiNetwork>,
}

impl WifiNetworks {
    /// What the camera saw, as a list to choose from: strongest first, each
    /// name once (its strongest), hidden networks (no name) left out.
    pub fn from_seen(seen: impl IntoIterator<Item = WifiNetwork>) -> Self {
        let mut networks: Vec<WifiNetwork> = vec![];
        for mut n in seen {
            if n.ssid.is_empty() || n.ssid.chars().all(|c| c == '\0') {
                continue;
            }
            n.bars = n.bars.min(BARS_MAX);
            match networks.iter_mut().find(|m| m.ssid == n.ssid) {
                Some(m) if n.bars > m.bars => *m = n,
                Some(_) => {}
                None => networks.push(n),
            }
        }
        // Stable: equal bars keep the camera's order.
        networks.sort_by_key(|n| std::cmp::Reverse(n.bars));
        Self { networks }
    }
}

/// Where a switch to another network is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChangeState {
    /// The camera took it; the hub is looking for it on the new network.
    Switching,
    /// It's on the new network, where the hub found it (`address`).
    Joined,
    /// The hub found it, still on the network it was on.
    Stayed,
    /// Kept for later: the camera is on its cable, which it goes on using.
    Saved,
    /// Not found after 3 minutes. The hub keeps it where it knew it;
    /// `POST …/locate` looks again.
    Lost,
}

impl ChangeState {
    /// The hub is still at it.
    pub fn going(self) -> bool {
        self == Self::Switching
    }
}

/// The hub's last switch of a camera's network: going on, or how it ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WifiChangeStatus {
    pub state: ChangeState,
    /// The network asked for.
    pub ssid: String,
    /// When it got to this state.
    #[serde(with = "crate::time")]
    pub since: DateTime<Utc>,
    /// Where the hub found the camera.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
}

/// `GET /v1/cameras/{id}/wifi`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CameraWifi {
    pub revision: String,
    /// How it's connected now, when the camera says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<Link>,
    /// The network it joins; empty when none is set.
    pub ssid: String,
    /// On Wi-Fi only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signal: Option<WifiSignal>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub band: Option<WifiBand>,
    /// It tests a network before it switches (Reolink `TestWifi`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub can_test: bool,
    /// It lists the networks it sees (`GET …/wifi/networks`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub can_scan: bool,
    /// The hub's last switch (not part of the revision).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<WifiChangeStatus>,
}

impl CameraWifi {
    /// With its revision: what a switch is checked against (the network it
    /// joins and how it's connected; not the signal, which moves on its own).
    pub fn sealed(mut self) -> Self {
        self.revision = revision(&(&self.link, &self.ssid));
        self
    }

    /// How a switch to `asked` ended, from a read where the hub found the
    /// camera.
    pub fn outcome(&self, asked: &str) -> ChangeState {
        if self.link == Some(Link::Lan) {
            ChangeState::Saved
        } else if self.ssid == asked {
            ChangeState::Joined
        } else {
            ChangeState::Stayed
        }
    }
}

/// The longest network name Wi-Fi allows, in bytes.
pub const SSID_MAX_BYTES: usize = 32;

/// `PUT /v1/cameras/{id}/wifi`: the network to switch to. `password` is
/// empty for an open network.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WifiChange {
    pub revision: String,
    pub ssid: String,
    #[serde(default)]
    pub password: String,
}

impl fmt::Debug for WifiChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Neither the password nor the home network's name.
        f.debug_struct("WifiChange")
            .field("revision", &self.revision)
            .finish_non_exhaustive()
    }
}

impl WifiChange {
    /// What Wi-Fi itself allows: a name of 1 to 32 bytes without control
    /// characters; no password (an open network), or a WPA passphrase of 8
    /// to 63 printable ASCII characters, or 64 hex digits.
    pub fn check(&self) -> Result<(), DriverError> {
        if self.ssid.is_empty() {
            return Err(invalid("the network needs a name"));
        }
        if self.ssid.len() > SSID_MAX_BYTES {
            return Err(invalid("a network name is at most 32 bytes"));
        }
        if self.ssid.chars().any(char::is_control) {
            return Err(invalid("a network name has no control characters"));
        }
        if !valid_wifi_password(&self.password) {
            return Err(invalid("a Wi-Fi password is 8 to 63 characters, or 64 hex digits"));
        }
        Ok(())
    }

    /// An open network: no password.
    pub fn open(&self) -> bool {
        self.password.is_empty()
    }
}

/// No password, a WPA passphrase (8 to 63 printable ASCII characters,
/// spaces included) or a raw key (64 hex digits).
pub fn valid_wifi_password(password: &str) -> bool {
    let n = password.len();
    password.is_empty()
        || ((8..=63).contains(&n) && password.bytes().all(|b| (0x20..=0x7e).contains(&b)))
        || (n == 64 && password.bytes().all(|b| b.is_ascii_hexdigit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(ssid: &str, password: &str) -> WifiChange {
        WifiChange {
            revision: "r".into(),
            ssid: ssid.into(),
            password: password.into(),
        }
    }

    fn wifi(ssid: &str, link: Option<Link>) -> CameraWifi {
        CameraWifi {
            revision: String::new(),
            link,
            ssid: ssid.into(),
            signal: None,
            band: None,
            can_test: true,
            can_scan: true,
            change: None,
        }
        .sealed()
    }

    #[test]
    fn names_and_passwords_are_what_wifi_allows() {
        for ok in [
            change("Home", "correct horse"),
            change("Home", ""),
            change(&"n".repeat(32), &"p".repeat(63)),
            change("Café ☕", "12345678"),
            change("Home", "with spaces ok"),
        ] {
            assert_eq!(ok.check(), Ok(()), "{:?} {}", ok.ssid, ok.password.len());
        }
        let hex: String = "0123456789abcdef".repeat(4);
        assert_eq!(change("Home", &hex).check(), Ok(()));
        for bad in [
            change("", "12345678"),
            change(&"n".repeat(33), "12345678"),
            // 11 characters, 33 bytes.
            change(&"☕".repeat(11), "12345678"),
            change("Home\n", "12345678"),
            change("Home", "short"),
            change("Home", &"p".repeat(65)),
            change("Home", &format!("{}g", &hex[..63])),
            change("Home", "pässword1"),
            change("Home", "tab\there!"),
        ] {
            assert!(matches!(bad.check(), Err(DriverError::InvalidSetting(_))), "{:?}", bad.ssid);
        }
    }

    #[test]
    fn the_password_never_shows_in_debug_output() {
        let c = change("Home-Network", "super-secret-1");
        let shown = format!("{c:?}");
        assert!(!shown.contains("super-secret-1") && !shown.contains("Home-Network"), "{shown}");
        // It is read from the request, and a request without one is an open network.
        let parsed: WifiChange = serde_json::from_value(serde_json::json!({ "revision": "r", "ssid": "Cafe" })).unwrap();
        assert!(parsed.open());
        assert!(serde_json::from_value::<WifiChange>(serde_json::json!({ "revision": "r", "ssid": "x", "extra": 1 })).is_err());
    }

    #[test]
    fn the_revision_follows_the_network_not_the_signal() {
        let a = wifi("Home", Some(Link::Wifi));
        let mut b = a.clone();
        b.signal = Some(WifiSignal {
            bars: 1,
            raw: 1,
            dbm: Some(-80),
        });
        b.change = Some(WifiChangeStatus {
            state: ChangeState::Switching,
            ssid: "Other".into(),
            since: DateTime::from_timestamp(0, 0).unwrap(),
            address: None,
        });
        assert_eq!(b.clone().sealed().revision, a.revision);
        assert_ne!(wifi("Home-5G", Some(Link::Wifi)).revision, a.revision);
        assert_ne!(wifi("Home", Some(Link::Lan)).revision, a.revision);
    }

    #[test]
    fn a_switch_ends_by_what_the_camera_says_where_it_was_found() {
        assert_eq!(wifi("Home-5G", Some(Link::Wifi)).outcome("Home-5G"), ChangeState::Joined);
        assert_eq!(wifi("Home", Some(Link::Wifi)).outcome("Home-5G"), ChangeState::Stayed);
        assert_eq!(wifi("Home-5G", Some(Link::Lan)).outcome("Home-5G"), ChangeState::Saved);
        assert_eq!(wifi("Home-5G", None).outcome("Home-5G"), ChangeState::Joined);
        assert!(ChangeState::Switching.going() && !ChangeState::Lost.going());
    }

    #[test]
    fn bars_come_from_dbm_when_thats_all_there_is() {
        assert_eq!(
            [-29, -55, -56, -65, -70, -80, -85, -90].map(WifiSignal::bars_of_dbm),
            [4, 4, 3, 3, 2, 1, 1, 0]
        );
    }

    #[test]
    fn the_list_is_strongest_first_each_name_once_without_hidden_ones() {
        let n = |ssid: &str, bars, secured| WifiNetwork {
            ssid: ssid.into(),
            bars,
            secured,
        };
        let list = WifiNetworks::from_seen([
            n("Neighbour", 1, true),
            n("Home", 2, true),
            n("", 4, true),
            n("Home", 4, true),
            n("Cafe", 3, false),
            n("Loud", 9, true),
        ]);
        let names: Vec<(&str, u8)> = list.networks.iter().map(|x| (x.ssid.as_str(), x.bars)).collect();
        assert_eq!(names, [("Home", 4), ("Loud", 4), ("Cafe", 3), ("Neighbour", 1)]);
    }
}
