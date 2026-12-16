//! Blue Iris's JSON interface (`POST /json` on its web server): the login's
//! two steps (`{"cmd":"login"}` hands a session; the second sends
//! `MD5("user:session:password")`, never the password), then `camlist`,
//! `alertlist` and pictures (`/image/<camera>?session=`).
//!
//! **A refused password is sent once**, then held 30 minutes for that
//! server and user: Blue Iris can ban an address after a few failed logins
//! ("Auto-ban IP after attempts"), permanently unless its owner set a
//! release. The first step alone sends nothing secret (the probe). Every
//! request carries a real User-Agent: Blue Iris bans short or empty ones
//! from outside the LAN. An ended session (`Invalid session`) logs in
//! again once.
//!
//! Facts from Blue Iris's help ("JSON interface", read for facts only) and
//! ha-blueiris (Apache-2.0).

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use camstead_bridge::{Endpoint, Guard, Trust, login_key};
use camstead_core::api::Detection;
use camstead_core::driver::DriverError;
use md5::{Digest, Md5};
use reqwest::StatusCode;
use serde_json::{Value, json};
use tokio::sync::Mutex;
use tokio::time::Instant;
use tracing::{debug, info};

pub const USER_AGENT: &str = "Camstead-hub/1 (home camera app; +https://mycamstead.com)";

/// How long things take; tests shorten them.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    pub request: Duration,
    pub hold: Duration,
    /// How often a watched camera's state and alerts are read.
    pub poll: Duration,
    pub pulse: Duration,
    pub event_ttl: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            request: Duration::from_secs(10),
            hold: camstead_bridge::guard::HOLD,
            poll: Duration::from_secs(2),
            pulse: Duration::from_secs(5),
            event_ttl: Duration::from_secs(10 * 60),
        }
    }
}

#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    #[error("Blue Iris refused the user or password")]
    Refused,
    #[error("Blue Iris refused this login; {0}")]
    Held(String),
    #[error("Blue Iris turned the hub's address away (its auto-ban)")]
    Banned,
    #[error("Blue Iris's certificate changed since its cameras were added; add them again")]
    CertChanged,
    #[error("nothing answers at that address")]
    Unreachable,
    #[error("Blue Iris unreachable: {0}")]
    Offline(String),
    #[error("Blue Iris answered {0}")]
    Status(u16),
    #[error("Blue Iris: {0}")]
    Failed(String),
    #[error("unexpected answer: {0}")]
    Bad(String),
}

impl Error {
    pub fn is_auth(&self) -> bool {
        matches!(self, Error::Refused | Error::Held(_))
    }
}

impl From<Error> for DriverError {
    fn from(e: Error) -> Self {
        match e {
            Error::Refused | Error::Held(_) => DriverError::AuthFailed,
            Error::Banned => DriverError::LockedOut(None),
            e @ (Error::CertChanged | Error::Unreachable | Error::Offline(_) | Error::Status(_)) => DriverError::Offline(e.to_string()),
            e @ (Error::Failed(_) | Error::Bad(_)) => DriverError::Other(e.to_string()),
        }
    }
}

/// The login's answer: `MD5("user:session:password")` in hex.
pub fn response(user: &str, session: &str, password: &str) -> String {
    hex::encode(Md5::digest(format!("{user}:{session}:{password}").as_bytes()))
}

/// One camera of `camlist`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Camera {
    /// Its short name (`optionValue`): every command names it so.
    pub short: String,
    pub name: String,
    pub enabled: bool,
    pub online: bool,
    pub motion: bool,
    pub triggered: bool,
    pub audio: bool,
    pub ptz: bool,
    pub width: u32,
    pub height: u32,
}

/// The cameras in `camlist`'s answer: groups and its cycles left out.
pub fn cameras_of(data: &Value) -> Vec<Camera> {
    let u32_of = |v: &Value| v.as_u64().and_then(|n| u32::try_from(n).ok()).unwrap_or(0);
    let mut out: Vec<Camera> = data
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|c| c["group"].is_null())
                .filter_map(|c| {
                    let short = c["optionValue"].as_str()?;
                    if short.is_empty() || short.starts_with('@') || short.eq_ignore_ascii_case("index") {
                        return None;
                    }
                    let name = c["optionDisplay"]
                        .as_str()
                        .unwrap_or(short)
                        .trim_start_matches('+')
                        .trim()
                        .to_string();
                    Some(Camera {
                        short: short.to_string(),
                        name: if name.is_empty() { short.to_string() } else { name },
                        enabled: c["isEnabled"].as_bool().unwrap_or(true),
                        online: c["isOnline"].as_bool().unwrap_or(true),
                        motion: c["isMotion"].as_bool().unwrap_or(false),
                        triggered: c["isTriggered"].as_bool().unwrap_or(false),
                        audio: c["audio"].as_bool().unwrap_or(false),
                        ptz: c["ptz"].as_bool().unwrap_or(false),
                        width: u32_of(&c["width"]),
                        height: u32_of(&c["height"]),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort_by(|a, b| a.short.cmp(&b.short));
    out
}

/// One alert of `alertlist`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alert {
    pub camera: String,
    pub path: String,
    pub date: i64,
    pub kinds: Vec<Detection>,
}

/// What an alert saw: its AI memo (`person:87%,car:61%`) and flags (AI
/// person 1<<26, vehicle 1<<27, wildlife 1<<31); motion otherwise.
pub fn kinds_of(memo: &str, flags: u64) -> Vec<Detection> {
    let mut out = Vec::new();
    let mut add = |d| {
        if !out.contains(&d) {
            out.push(d);
        }
    };
    for part in memo.split([',', ';']) {
        let label = part.split(':').next().unwrap_or_default().trim().to_ascii_lowercase();
        match label.as_str() {
            "person" | "people" | "face" => add(Detection::Person),
            "car" | "truck" | "bus" | "motorcycle" | "bicycle" | "vehicle" | "plate" => add(Detection::Vehicle),
            "dog" | "cat" | "bird" | "animal" | "deer" | "bear" | "horse" => add(Detection::Pet),
            _ => {}
        }
    }
    if flags & (1 << 26) != 0 {
        add(Detection::Person);
    }
    if flags & (1 << 27) != 0 {
        add(Detection::Vehicle);
    }
    if flags & (1 << 31) != 0 {
        add(Detection::Pet);
    }
    if out.is_empty() {
        out.push(Detection::Motion);
    }
    out.sort();
    out
}

pub fn alerts_of(data: &Value) -> Vec<Alert> {
    data.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| {
                    let flags = x["flags"].as_u64().unwrap_or(0);
                    // A cancelled alert (1<<23) isn't one.
                    if flags & (1 << 23) != 0 {
                        return None;
                    }
                    Some(Alert {
                        camera: x["camera"].as_str()?.to_string(),
                        path: x["path"].as_str().unwrap_or_default().to_string(),
                        date: x["date"].as_i64().unwrap_or(0),
                        kinds: kinds_of(x["memo"].as_str().unwrap_or_default(), flags),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// One Blue Iris server, shared by its cameras.
pub struct Server {
    endpoint: Endpoint,
    user: String,
    password: String,
    key: String,
    trust: Trust,
    http: reqwest::Client,
    guard: Arc<Guard>,
    timing: Timing,
    session: Mutex<Option<String>>,
    camlist: Mutex<Option<(Instant, Vec<Camera>)>>,
}

impl std::fmt::Debug for Server {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Server")
            .field("base", &self.endpoint.base())
            .finish_non_exhaustive()
    }
}

/// The first step of the login: a session, nothing secret sent (the probe).
pub async fn hello(http: &reqwest::Client, base: &str) -> Result<String, Error> {
    let resp = http
        .post(format!("{base}/json"))
        .header(reqwest::header::USER_AGENT, USER_AGENT)
        .json(&json!({ "cmd": "login" }))
        .send()
        .await
        .map_err(|e| {
            if e.is_connect() {
                Error::Unreachable
            } else {
                Error::Offline(camstead_bridge::transport_error(&e))
            }
        })?;
    if resp.status() == StatusCode::FORBIDDEN {
        return Err(Error::Banned);
    }
    let v: Value = resp.json().await.map_err(|_| Error::Bad("not Blue Iris's JSON interface".into()))?;
    v["session"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .ok_or_else(|| Error::Bad("not Blue Iris's JSON interface".into()))
}

impl Server {
    pub fn new(endpoint: Endpoint, user: &str, password: &str, trust: Trust, guard: Arc<Guard>, timing: Timing) -> Result<Self, Error> {
        let http = camstead_bridge::http_client(&trust, timing.request).map_err(Error::Bad)?;
        Ok(Self {
            key: login_key(&format!("{}://{}", endpoint.scheme.as_str(), endpoint.keep()), user, password),
            endpoint,
            user: user.to_string(),
            password: password.to_string(),
            trust,
            http,
            guard,
            timing,
            session: Mutex::new(None),
            camlist: Mutex::new(None),
        })
    }

    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }

    pub fn trust(&self) -> &Trust {
        &self.trust
    }

    pub fn timing(&self) -> Timing {
        self.timing
    }

    pub fn user(&self) -> &str {
        &self.user
    }

    pub fn password(&self) -> &str {
        &self.password
    }

    fn transport(&self, e: &reqwest::Error) -> Error {
        if self.trust.refused() {
            Error::CertChanged
        } else if e.is_connect() {
            Error::Unreachable
        } else {
            Error::Offline(camstead_bridge::transport_error(e))
        }
    }

    async fn post(&self, body: &Value) -> Result<Value, Error> {
        let resp = self
            .http
            .post(format!("{}/json", self.endpoint.base()))
            .header(reqwest::header::USER_AGENT, USER_AGENT)
            .json(body)
            .send()
            .await
            .map_err(|e| self.transport(&e))?;
        match resp.status() {
            s if s.is_success() => resp.json().await.map_err(|_| Error::Bad("Blue Iris's answer isn't JSON".into())),
            StatusCode::FORBIDDEN => Err(Error::Banned),
            s => Err(Error::Status(s.as_u16())),
        }
    }

    /// The password's one try (both steps), unless a session is open.
    async fn session(&self, slot: &mut Option<String>) -> Result<String, Error> {
        if let Some(s) = slot.as_ref() {
            return Ok(s.clone());
        }
        self.guard.check(&self.key).map_err(|h| Error::Held(h.to_string()))?;
        let first = self.post(&json!({ "cmd": "login" })).await?;
        let session = first["session"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| Error::Bad("Blue Iris gave no session".into()))?
            .to_string();
        let answer = self
            .post(&json!({ "cmd": "login", "session": session, "response": response(&self.user, &session, &self.password) }))
            .await?;
        if answer["result"] != "success" {
            info!(blueiris = %self.endpoint.base(), "Blue Iris refused the login; not sending it again for 30 minutes");
            self.guard.refuse(&self.key);
            return Err(Error::Refused);
        }
        self.guard.accepted(&self.key);
        debug!(blueiris = %self.endpoint.base(), version = ?answer["data"]["version"].as_str(), "Blue Iris: logged in");
        *slot = Some(session.clone());
        Ok(session)
    }

    pub async fn login(&self) -> Result<(), Error> {
        let mut slot = self.session.lock().await;
        self.session(&mut slot).await.map(|_| ())
    }

    /// A command with the session, logging in again once when it ended.
    pub async fn cmd(&self, cmd: &str, extra: Value) -> Result<Value, Error> {
        for attempt in 0..2 {
            let session = {
                let mut slot = self.session.lock().await;
                self.session(&mut slot).await?
            };
            let mut body = json!({ "cmd": cmd, "session": session });
            if let (Some(b), Some(e)) = (body.as_object_mut(), extra.as_object()) {
                b.extend(e.clone());
            }
            let v = self.post(&body).await?;
            if v["result"] == "success" {
                return Ok(v["data"].clone());
            }
            let reason = v["data"]["reason"].as_str().unwrap_or_default().to_string();
            if attempt == 0 && reason.to_ascii_lowercase().contains("session") {
                let mut slot = self.session.lock().await;
                if slot.as_deref() == Some(session.as_str()) {
                    *slot = None;
                }
                debug!(blueiris = %self.endpoint.base(), "Blue Iris: the session ended; logging in again");
                continue;
            }
            return Err(Error::Failed(if reason.is_empty() { cmd.to_string() } else { reason }));
        }
        Err(Error::Bad("the session wouldn't stay open".into()))
    }

    /// The cameras, read again after a second (every watched camera asks).
    pub async fn cameras(&self) -> Result<Vec<Camera>, Error> {
        let mut slot = self.camlist.lock().await;
        if let Some((at, cams)) = slot.as_ref()
            && at.elapsed() < Duration::from_millis(900)
        {
            return Ok(cams.clone());
        }
        let cams = cameras_of(&self.cmd("camlist", json!({})).await?);
        *slot = Some((Instant::now(), cams.clone()));
        Ok(cams)
    }

    /// `camera`'s alerts since `from` (Unix seconds, Blue Iris's clock).
    pub async fn alerts(&self, camera: &str, from: i64) -> Result<Vec<Alert>, Error> {
        let data = self.cmd("alertlist", json!({ "camera": camera, "startdate": from })).await?;
        Ok(alerts_of(&data))
    }

    pub async fn snapshot(&self, camera: &str) -> Result<Bytes, Error> {
        for attempt in 0..2 {
            let session = {
                let mut slot = self.session.lock().await;
                self.session(&mut slot).await?
            };
            let resp = self
                .http
                .get(format!("{}/image/{camera}", self.endpoint.base()))
                .query(&[("q", "80"), ("session", session.as_str())])
                .header(reqwest::header::USER_AGENT, USER_AGENT)
                .send()
                .await
                .map_err(|e| self.transport(&e))?;
            let status = resp.status();
            let body = resp.bytes().await.map_err(|e| self.transport(&e))?;
            if status.is_success() && body.starts_with(&[0xff, 0xd8]) {
                return Ok(body);
            }
            if attempt == 0 && matches!(status.as_u16(), 401 | 403) {
                *self.session.lock().await = None;
                continue;
            }
            return Err(Error::Status(status.as_u16()));
        }
        Err(Error::Bad("no picture".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answer_and_the_lists() {
        assert_eq!(response("admin", "abc", "pw"), hex::encode(Md5::digest(b"admin:abc:pw")));
        let list = json!([
            { "optionDisplay": "+All cameras", "optionValue": "Index", "group": ["drive", "door"] },
            { "optionDisplay": "+Cycle", "optionValue": "@Index" },
            { "optionDisplay": "Front door", "optionValue": "door", "isEnabled": true, "isOnline": true, "audio": true, "width": 1920, "height": 1080 },
            { "optionDisplay": "Driveway", "optionValue": "drive", "isEnabled": true, "isOnline": false, "isMotion": true },
        ]);
        let cams = cameras_of(&list);
        let shorts: Vec<&str> = cams.iter().map(|c| c.short.as_str()).collect();
        assert_eq!(shorts, ["door", "drive"]);
        assert_eq!((cams[0].name.as_str(), cams[0].width, cams[0].audio), ("Front door", 1920, true));
        assert!(!cams[1].online && cams[1].motion);
        assert_eq!(kinds_of("person:87%,car:61%", 0), [Detection::Person, Detection::Vehicle]);
        assert_eq!(kinds_of("", 1 << 31), [Detection::Pet]);
        assert_eq!(kinds_of("", 1 << 17), [Detection::Motion]);
        let alerts = alerts_of(&json!([
            { "camera": "door", "path": "@1", "date": 10, "memo": "person:90%", "flags": 0 },
            { "camera": "door", "path": "@2", "date": 11, "memo": "", "flags": 1 << 23 },
        ]));
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].kinds, [Detection::Person]);
    }
}
