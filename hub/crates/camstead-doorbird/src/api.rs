//! A DoorBird's LAN API (`/bha-api/…`), as DoorBird's "LAN-2-LAN API"
//! document describes it (read for facts) and doorbirdpy (MIT) calls it.
//!
//! Every request carries the DoorBird user's login (HTTP Basic). The door
//! station answers `401` to a wrong one and `423` once it has locked the
//! API after several; `204` when the user lacks the right a call needs;
//! `503` while busy. It takes about one connection a second: requests to
//! one door station are spaced by [`Timing::pace`].
//!
//! Only the calls in [`USED`] are ever made. The door station's relays
//! (`open-door.cgi`), its restart, SIP and schedule calls are never sent.

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use camstead_bridge::{Endpoint, Guard, Held, Trust};
use camstead_core::driver::DriverError;
use reqwest::{RequestBuilder, Response, StatusCode};
use serde_json::Value;
use tokio::sync::Mutex;
use tokio::time::Instant;
use tracing::info;

/// The API's calls this crate makes, and no other.
pub const USED: [&str; 5] = ["info.cgi", "image.cgi", "monitor.cgi", "audio-receive.cgi", "audio-transmit.cgi"];

#[derive(Debug, Clone, Copy)]
pub struct Timing {
    /// A whole request (the long ones: until they're dropped).
    pub request: Duration,
    /// Between two connections to one door station.
    pub pace: Duration,
    /// A refused login is held this long.
    pub hold: Duration,
    /// How long a press shows as a visitor.
    pub pulse: Duration,
    /// A motion the door station never said ended, ended.
    pub motion_ttl: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            request: Duration::from_secs(10),
            pace: Duration::from_secs(1),
            hold: camstead_bridge::guard::HOLD,
            pulse: Duration::from_secs(10),
            motion_ttl: Duration::from_secs(60),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("the DoorBird refused the login")]
    Refused,
    #[error("{0}")]
    Held(Held),
    #[error("the DoorBird locked its API after wrong logins")]
    Locked,
    #[error("this DoorBird user lacks the right to {0}")]
    NoRight(&'static str),
    #[error("the DoorBird is busy")]
    Busy,
    #[error("the DoorBird: {0}")]
    Offline(String),
    #[error("the DoorBird answered {0}")]
    Unexpected(String),
}

impl From<Error> for DriverError {
    fn from(e: Error) -> Self {
        match e {
            Error::Refused | Error::Held(_) => DriverError::AuthFailed,
            // The document says a minute.
            Error::Locked => DriverError::LockedOut(Some(60)),
            Error::NoRight(what) => DriverError::Unsupported(format!("this DoorBird user lacks the right to {what}")),
            Error::Busy => DriverError::Offline("the DoorBird is busy".into()),
            Error::Offline(m) | Error::Unexpected(m) => DriverError::Offline(m),
        }
    }
}

/// What `info.cgi` says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Info {
    /// `DoorBird D2101V`.
    pub device_type: Option<String>,
    /// The firmware and its build.
    pub firmware: Option<String>,
    pub mac: Option<String>,
}

pub fn read_info(v: &Value) -> Info {
    let first = &v["BHA"]["VERSION"][0];
    let s = |k: &str| first[k].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    let firmware = match (s("FIRMWARE"), s("BUILD_NUMBER")) {
        (Some(f), Some(b)) => Some(format!("{f} build {b}")),
        (f, _) => f,
    };
    Info {
        device_type: s("DEVICE-TYPE"),
        firmware,
        mac: s("PRIMARY_MAC_ADDR").or_else(|| s("WIFI_MAC_ADDR")),
    }
}

/// One connection a second to one door station.
#[derive(Debug, Default)]
pub struct Pace {
    last: Mutex<Option<Instant>>,
}

impl Pace {
    pub async fn wait(&self, gap: Duration) {
        let mut last = self.last.lock().await;
        if let Some(t) = *last {
            tokio::time::sleep_until(t + gap).await;
        }
        *last = Some(Instant::now());
    }
}

/// Whether a DoorBird's API answers at `base` (no login sent): `info.cgi`
/// asks for one (or, already allowed, answers).
pub async fn hello(http: &reqwest::Client, base: &str) -> Result<(), String> {
    let r = http
        .get(format!("{base}/bha-api/info.cgi"))
        .send()
        .await
        .map_err(|e| camstead_bridge::transport_error(&e))?;
    match r.status().as_u16() {
        200 | 204 | 401 | 423 => Ok(()),
        s => Err(format!("not a DoorBird's API (HTTP {s})")),
    }
}

/// One door station, with one DoorBird user.
pub struct Device {
    ep: Endpoint,
    user: String,
    password: String,
    trust: Trust,
    http: reqwest::Client,
    long: reqwest::Client,
    guard: Arc<Guard>,
    key: String,
    pace: Arc<Pace>,
    timing: Timing,
}

impl std::fmt::Debug for Device {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Device").field("door", &self.ep.base()).finish_non_exhaustive()
    }
}

impl Device {
    pub fn new(
        ep: Endpoint,
        user: &str,
        password: &str,
        trust: Trust,
        guard: Arc<Guard>,
        pace: Arc<Pace>,
        timing: Timing,
    ) -> Result<Self, Error> {
        let http = camstead_bridge::http_client(&trust, timing.request).map_err(Error::Offline)?;
        // The monitor and the sound stay open: no limit on the whole request.
        let long = reqwest::Client::builder()
            .tls_backend_preconfigured(trust.client_config().map_err(Error::Offline)?)
            .connect_timeout(Duration::from_secs(5))
            .tcp_keepalive(Some(Duration::from_secs(15)))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| Error::Offline(format!("http client: {e}")))?;
        let key = camstead_bridge::login_key(&ep.keep(), user, password);
        Ok(Self {
            ep,
            user: user.to_string(),
            password: password.to_string(),
            trust,
            http,
            long,
            guard,
            key,
            pace,
            timing,
        })
    }

    pub fn endpoint(&self) -> &Endpoint {
        &self.ep
    }

    pub fn trust(&self) -> &Trust {
        &self.trust
    }

    pub fn user(&self) -> &str {
        &self.user
    }

    pub fn password(&self) -> &str {
        &self.password
    }

    pub fn timing(&self) -> Timing {
        self.timing
    }

    /// Waits for the door station's next connection slot (RTSP too).
    pub async fn paced(&self) {
        self.pace.wait(self.timing.pace).await;
    }

    pub fn url(&self, cgi: &str) -> String {
        debug_assert!(USED.contains(&cgi), "{cgi} isn't a call this crate makes");
        format!("{}/bha-api/{cgi}", self.ep.base())
    }

    fn get(&self, cgi: &str, long: bool) -> RequestBuilder {
        let client = if long { &self.long } else { &self.http };
        client.get(self.url(cgi)).basic_auth(&self.user, Some(&self.password))
    }

    /// For the talk upload (`talk.rs`).
    pub fn post_long(&self, cgi: &str) -> RequestBuilder {
        self.long.post(self.url(cgi)).basic_auth(&self.user, Some(&self.password))
    }

    /// The login held after a refusal (nothing sent until it's over).
    pub fn check(&self) -> Result<(), Error> {
        self.guard.check(&self.key).map_err(Error::Held)
    }

    /// Sends `req` in the next slot; `what` the call needs the right to.
    pub async fn send(&self, req: RequestBuilder, what: &'static str) -> Result<Response, Error> {
        self.check()?;
        self.paced().await;
        let r = req
            .send()
            .await
            .map_err(|e| Error::Offline(format!("{}: {}", self.ep.base(), camstead_bridge::transport_error(&e))))?;
        self.answer(r, what)
    }

    /// What an answer means; a `401` held for this login.
    pub fn answer(&self, r: Response, what: &'static str) -> Result<Response, Error> {
        match r.status() {
            StatusCode::OK => {
                self.guard.accepted(&self.key);
                Ok(r)
            }
            StatusCode::UNAUTHORIZED => {
                info!(door = %self.ep.base(), user = %self.user, "the DoorBird refused the login; not sending it again for 30 minutes");
                self.guard.refuse(&self.key);
                Err(Error::Refused)
            }
            StatusCode::LOCKED => Err(Error::Locked),
            StatusCode::NO_CONTENT => {
                self.guard.accepted(&self.key);
                Err(Error::NoRight(what))
            }
            StatusCode::SERVICE_UNAVAILABLE => Err(Error::Busy),
            // The monitor's streams are all taken.
            s if s.as_u16() == 509 => Err(Error::Busy),
            s => Err(Error::Unexpected(format!("HTTP {}", s.as_u16()))),
        }
    }

    pub async fn info(&self) -> Result<Info, Error> {
        let r = self.send(self.get("info.cgi", false), "read its details").await?;
        let v: Value = r.json().await.map_err(|_| Error::Unexpected("info.cgi didn't read".into()))?;
        Ok(read_info(&v))
    }

    pub async fn snapshot(&self) -> Result<Bytes, Error> {
        let r = self.send(self.get("image.cgi", false), "see its picture").await?;
        r.bytes().await.map_err(|e| Error::Offline(camstead_bridge::transport_error(&e)))
    }

    /// The doorbell's presses and the motion sensor, as a multipart stream
    /// of `doorbell:H` and `motionsensor:L` lines.
    pub async fn monitor(&self) -> Result<Response, Error> {
        let req = self.get("monitor.cgi", true).query(&[("ring", "doorbell,motionsensor")]);
        self.send(req, "watch its doorbell and motion").await
    }

    /// The door station's microphone: µ-law at 8 kHz, raw.
    pub async fn audio(&self) -> Result<Response, Error> {
        self.send(self.get("audio-receive.cgi", true), "hear its sound").await
    }

    pub fn rtsp_link(&self, port: u16, path: &str) -> String {
        format!("rtsp://{}:{port}{path}", self.ep.url_host())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn info_reads_what_the_document_shows() {
        let v = json!({ "BHA": { "RETURNCODE": "1", "VERSION": [{
            "FIRMWARE": "000125", "BUILD_NUMBER": "15870439", "WIFI_MAC_ADDR": "1234ABCD",
            "RELAYS": ["1", "2"], "DEVICE-TYPE": "DoorBird D2101V" }] } });
        assert_eq!(
            read_info(&v),
            Info {
                device_type: Some("DoorBird D2101V".into()),
                firmware: Some("000125 build 15870439".into()),
                mac: Some("1234ABCD".into()),
            }
        );
        assert_eq!(read_info(&json!({})), Info::default());
    }

    #[test]
    fn the_door_is_never_opened() {
        for never in ["open-door.cgi", "restart.cgi", "sip.cgi", "schedule.cgi", "light-on.cgi"] {
            assert!(!USED.contains(&never));
        }
    }

    #[tokio::test(start_paused = true)]
    async fn connections_are_a_second_apart() {
        let pace = Pace::default();
        let t0 = Instant::now();
        pace.wait(Duration::from_secs(1)).await;
        pace.wait(Duration::from_secs(1)).await;
        pace.wait(Duration::from_secs(1)).await;
        assert!(t0.elapsed() >= Duration::from_secs(2));
    }
}
