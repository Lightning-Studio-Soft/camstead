//! The Open GoPro HTTP calls the hub makes (port 8080, no login over USB
//! or the camera's own Wi-Fi), and nothing else: never the shutter, a
//! setting, a preset or the camera's media.
//!
//! Answers: `200` with JSON or nothing; `501` for a call the model doesn't
//! have (HERO9 to HERO11 have no webcam over Wi-Fi); `500` from HERO13's
//! firmware 01.10.00 for the webcam's calls. Both mean "not this way".

use std::time::Duration;

use camstead_bridge::Trust;
use serde_json::Value;

/// Every path the driver calls (tests check the fake saw nothing else).
pub const USED: [&str; 9] = [
    "/gopro/webcam/status",
    "/gopro/webcam/start",
    "/gopro/webcam/stop",
    "/gopro/webcam/exit",
    "/gopro/camera/stream/start",
    "/gopro/camera/stream/stop",
    "/gopro/camera/keep_alive",
    "/gopro/camera/info",
    "/gopro/version",
];

/// The camera's HTTP port.
pub const PORT: u16 = 8080;

/// Where the camera sends its stream when no port is named.
pub const UDP_PORT: u16 = 8554;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// The model doesn't do that (501, or HERO13's 500).
    #[error("the camera doesn't do that")]
    Unsupported,
    /// Something answered, not a GoPro.
    #[error("not a GoPro: {0}")]
    NotGopro(String),
    #[error("{0}")]
    Failed(String),
}

/// The webcam's state (`/gopro/webcam/status`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WebcamStatus {
    /// 0 off, 1 idle, 2 high power preview, 3 low power preview.
    pub status: i64,
    pub error: i64,
}

/// What the camera says about itself (`/gopro/camera/info`, HERO12 and
/// later).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Info {
    pub model: Option<String>,
    pub serial: Option<String>,
    pub firmware: Option<String>,
}

/// A GoPro's HTTP API.
#[derive(Debug, Clone)]
pub struct Camera {
    base: String,
    http: reqwest::Client,
}

impl Camera {
    pub fn new(host: &str, port: u16, timeout: Duration) -> Result<Self, Error> {
        let http = camstead_bridge::http_client(&Trust::first_use(), timeout).map_err(Error::Failed)?;
        Ok(Self {
            base: format!("http://{}:{port}", camstead_bridge::endpoint::url_host(host)),
            http,
        })
    }

    async fn get(&self, path: &str, query: &[(&str, String)]) -> Result<Option<Value>, Error> {
        debug_assert!(USED.contains(&path), "{path} isn't a call the driver makes");
        let resp = self
            .http
            .get(format!("{}{path}", self.base))
            .query(query)
            .send()
            .await
            .map_err(|e| Error::Failed(camstead_bridge::transport_error(&e)))?;
        match resp.status().as_u16() {
            200 => {}
            500 | 501 => return Err(Error::Unsupported),
            404 => return Err(Error::NotGopro(format!("{path} isn't there"))),
            code => return Err(Error::Failed(format!("HTTP {code}"))),
        }
        let body = resp
            .bytes()
            .await
            .map_err(|e| Error::Failed(camstead_bridge::transport_error(&e)))?;
        if body.iter().all(u8::is_ascii_whitespace) {
            return Ok(None);
        }
        Ok(serde_json::from_slice(&body).ok())
    }

    /// The webcam's state: the check that a GoPro answers, without a login.
    pub async fn status(&self) -> Result<WebcamStatus, Error> {
        let v = self
            .get("/gopro/webcam/status", &[])
            .await?
            .ok_or_else(|| Error::NotGopro("no webcam status".into()))?;
        let status = v["status"].as_i64().ok_or_else(|| Error::NotGopro("no webcam status".into()))?;
        Ok(WebcamStatus {
            status,
            error: v["error"].as_i64().unwrap_or(0),
        })
    }

    /// The model, serial and firmware (HERO12 and later; older models
    /// answer nothing here).
    pub async fn info(&self) -> Info {
        match self.get("/gopro/camera/info", &[]).await {
            Ok(Some(v)) => {
                let s = |k: &str| v[k].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
                Info {
                    model: s("model_name"),
                    serial: s("serial_number"),
                    firmware: s("firmware_version"),
                }
            }
            _ => Info::default(),
        }
    }

    /// The Open GoPro version (`2.0`), when the camera says it.
    pub async fn version(&self) -> Option<String> {
        self.get("/gopro/version", &[]).await.ok().flatten()?["version"]
            .as_str()
            .map(str::to_string)
    }

    fn port_query(port: u16) -> Vec<(&'static str, String)> {
        // HERO9 and HERO10 take no port: the default is asked by saying none.
        if port == UDP_PORT {
            Vec::new()
        } else {
            vec![("port", port.to_string())]
        }
    }

    /// The webcam's stream to the asker's address, on `port` (MPEG-TS).
    pub async fn start_webcam(&self, port: u16) -> Result<(), Error> {
        self.get("/gopro/webcam/start", &Self::port_query(port)).await.map(|_| ())
    }

    pub async fn stop_webcam(&self) -> Result<(), Error> {
        self.get("/gopro/webcam/stop", &[]).await.map(|_| ())
    }

    pub async fn exit_webcam(&self) -> Result<(), Error> {
        self.get("/gopro/webcam/exit", &[]).await.map(|_| ())
    }

    /// The viewfinder's preview stream to the asker's address (MPEG-TS),
    /// where the webcam isn't offered.
    pub async fn start_preview(&self, port: u16) -> Result<(), Error> {
        self.get("/gopro/camera/stream/start", &Self::port_query(port)).await.map(|_| ())
    }

    pub async fn stop_preview(&self) -> Result<(), Error> {
        self.get("/gopro/camera/stream/stop", &[]).await.map(|_| ())
    }

    /// Keeps the camera from powering down while it streams (every 3 s,
    /// as GoPro asks).
    pub async fn keep_alive(&self) -> Result<(), Error> {
        self.get("/gopro/camera/keep_alive", &[]).await.map(|_| ())
    }
}

/// A GoPro's address over USB, from the hub's own address on the camera's
/// USB network: `172.2X.1YZ.51` for a hub at `172.2X.1YZ.*`.
pub fn usb_camera_of(hub: std::net::IpAddr) -> Option<std::net::Ipv4Addr> {
    let std::net::IpAddr::V4(v4) = hub else { return None };
    let [a, b, c, d] = v4.octets();
    ((a, b / 10, c / 100) == (172, 2, 1) && d != 51).then(|| std::net::Ipv4Addr::new(a, b, c, 51))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_usb_camera_is_at_dot_51() {
        assert_eq!(
            usb_camera_of("172.24.106.52".parse().unwrap()),
            Some("172.24.106.51".parse().unwrap())
        );
        assert_eq!(
            usb_camera_of("172.29.199.10".parse().unwrap()),
            Some("172.29.199.51".parse().unwrap())
        );
        for not in ["172.17.0.1", "172.24.99.52", "192.168.1.20", "172.24.106.51", "::1"] {
            assert_eq!(usb_camera_of(not.parse().unwrap()), None, "{not}");
        }
    }

    #[test]
    fn the_default_port_is_asked_by_naming_none() {
        assert!(Camera::port_query(UDP_PORT).is_empty());
        assert_eq!(Camera::port_query(20011), vec![("port", "20011".to_string())]);
    }
}
