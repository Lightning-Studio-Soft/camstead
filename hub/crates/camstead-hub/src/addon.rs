//! Home Assistant add-on support (`hub/config.yaml`). The Supervisor writes
//! the user's add-on options to `/data/options.json`; command-line flags and
//! environment variables still win.

use std::path::Path;

use serde::Deserialize;

/// The add-on options; empty strings count as unset. No `Debug`: it holds the
/// TURN secret and the MQTT broker's password.
#[derive(Default, Deserialize)]
pub struct Options {
    #[serde(default)]
    pub cloud_url: Option<String>,
    /// Comma-separated `host[:port]` (e.g. the Tailscale add-on's IP).
    #[serde(default)]
    pub advertise: Option<String>,
    #[serde(default)]
    pub turn_url: Option<String>,
    #[serde(default)]
    pub turn_secret: Option<String>,
    /// External camera drivers, comma separated paths (in the add-on's
    /// config folder, `/config`).
    #[serde(default)]
    pub drivers: Option<String>,
    /// `mqtt://[user@]host[:port]` (ADR 0022); the password goes in `mqtt_password`.
    #[serde(default)]
    pub mqtt_url: Option<String>,
    #[serde(default)]
    pub mqtt_password: Option<String>,
    #[serde(default)]
    pub mqtt_prefix: Option<String>,
    #[serde(default)]
    pub mqtt_discovery_prefix: Option<String>,
}

fn set(v: Option<String>) -> Option<String> {
    v.map(|u| u.trim().to_string()).filter(|u| !u.is_empty())
}

/// The add-on options, or all unset when there is no (valid) file.
pub fn options(data_dir: &Path) -> Options {
    let Some(raw) = std::fs::read_to_string(data_dir.join("options.json")).ok() else {
        return Options::default();
    };
    let o: Options = serde_json::from_str(&raw).unwrap_or_default();
    Options {
        cloud_url: set(o.cloud_url),
        advertise: set(o.advertise),
        turn_url: set(o.turn_url),
        turn_secret: set(o.turn_secret),
        drivers: set(o.drivers),
        mqtt_url: set(o.mqtt_url),
        mqtt_password: set(o.mqtt_password),
        mqtt_prefix: set(o.mqtt_prefix),
        mqtt_discovery_prefix: set(o.mqtt_discovery_prefix),
    }
}

/// The `cloud_url` add-on option, if the file exists and sets one.
pub fn cloud_url(data_dir: &Path) -> Option<String> {
    options(data_dir).cloud_url
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir_with(options: Option<&str>) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("camstead-addon-{}", camstead_core::ids::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        if let Some(o) = options {
            std::fs::write(dir.join("options.json"), o).unwrap();
        }
        dir
    }

    #[test]
    fn reads_the_cloud_url_option() {
        let dir = dir_with(Some(r#"{"cloud_url":" https://api.example.org "}"#));
        assert_eq!(cloud_url(&dir).as_deref(), Some("https://api.example.org"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reads_the_remote_access_options() {
        let dir = dir_with(Some(
            r#"{"cloud_url":"","advertise":"100.101.102.103, hub.tail1234.ts.net","turn_url":" helper.example.net:3478 ","turn_secret":"s3cret","drivers":" /config/acme "}"#,
        ));
        let o = options(&dir);
        assert_eq!(o.cloud_url, None);
        assert_eq!(o.advertise.as_deref(), Some("100.101.102.103, hub.tail1234.ts.net"));
        assert_eq!(o.turn_url.as_deref(), Some("helper.example.net:3478"));
        assert_eq!(o.turn_secret.as_deref(), Some("s3cret"));
        assert_eq!(o.drivers.as_deref(), Some("/config/acme"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reads_the_mqtt_options() {
        let dir = dir_with(Some(
            r#"{"mqtt_url":" mqtt://camstead@core-mosquitto ","mqtt_password":"pw","mqtt_prefix":"","mqtt_discovery_prefix":"ha"}"#,
        ));
        let o = options(&dir);
        assert_eq!(o.mqtt_url.as_deref(), Some("mqtt://camstead@core-mosquitto"));
        assert_eq!(o.mqtt_password.as_deref(), Some("pw"));
        assert_eq!(o.mqtt_prefix, None);
        assert_eq!(o.mqtt_discovery_prefix.as_deref(), Some("ha"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn no_file_empty_or_bad_options_mean_none() {
        for options in [None, Some("{}"), Some(r#"{"cloud_url":""}"#), Some("not json")] {
            let dir = dir_with(options);
            assert_eq!(cloud_url(&dir), None, "{options:?}");
            std::fs::remove_dir_all(dir).unwrap();
        }
    }

    /// The add-on manifest names the version the image is built from.
    #[test]
    fn addon_manifest_matches_the_crate() {
        let manifest = include_str!("../../../config.yaml");
        assert!(
            manifest.contains(&format!("version: \"{}\"", env!("CARGO_PKG_VERSION"))),
            "bump hub/config.yaml's version with the crate"
        );
        for key in [
            "slug: camstead_hub",
            "host_network: true",
            "aarch64",
            "amd64",
            "mqtt_url: str?",
            "mqtt_password: password?",
        ] {
            assert!(manifest.contains(key), "config.yaml lacks {key}");
        }
    }
}
