//! One Frigate server's HTTP API: `/api/version` (no login: the probe),
//! `POST /api/login` for its JWT on the authenticated port (8971, its own
//! certificate), `/api/config` (the cameras, their live streams, go2rtc's
//! restream and its login), and `/api/<camera>/latest.jpg`.
//!
//! **A refused password is sent once**, then held 30 minutes for that
//! server and user (Frigate can rate-limit logins, `auth.failed_login_rate_limit`).
//! Frigate's tokens aren't refreshed when sent as a bearer: a `401` on a
//! call after a login logs in again, once (that password was taken).
//! Without a password (port 5000, or `auth.enabled: false`) nothing is
//! sent.
//!
//! Facts from Frigate's code and docs (MIT).

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use camstead_bridge::{Endpoint, Guard, Trust, login_key};
use camstead_core::api::Detection;
use camstead_core::driver::DriverError;
use reqwest::StatusCode;
use reqwest::header::{AUTHORIZATION, SET_COOKIE};
use serde_json::{Value, json};
use tokio::sync::Mutex;
use tracing::{debug, info};

/// How long things take; tests shorten them.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    pub request: Duration,
    pub hold: Duration,
    pub pulse: Duration,
    pub event_ttl: Duration,
    /// How long `/api/config` answers for (streams and the restream's login).
    pub config_fresh: Duration,
    /// A ping on the WebSocket this often; nothing for `stall`: it's dead.
    pub ping: Duration,
    pub stall: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            request: Duration::from_secs(10),
            hold: camstead_bridge::guard::HOLD,
            pulse: Duration::from_secs(5),
            event_ttl: Duration::from_secs(10 * 60),
            config_fresh: Duration::from_secs(60),
            ping: Duration::from_secs(30),
            stall: Duration::from_secs(75),
        }
    }
}

#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    #[error("Frigate refused the user or password")]
    Refused,
    #[error("Frigate refused this login; {0}")]
    Held(String),
    #[error("Frigate asks for a login: type its user and password (or use port 5000)")]
    NeedsLogin,
    #[error("Frigate asks the hub to slow down (too many logins)")]
    Busy,
    #[error("Frigate's certificate changed since its cameras were added; add them again")]
    CertChanged,
    #[error("nothing answers at that address")]
    Unreachable,
    #[error("Frigate unreachable: {0}")]
    Offline(String),
    #[error("Frigate doesn't have that ({0})")]
    NotFound(String),
    #[error("Frigate answered {0}")]
    Status(u16),
    #[error("unexpected answer: {0}")]
    Bad(String),
}

impl Error {
    pub fn is_auth(&self) -> bool {
        matches!(self, Error::Refused | Error::Held(_) | Error::NeedsLogin)
    }
}

impl From<Error> for DriverError {
    fn from(e: Error) -> Self {
        match e {
            Error::Refused | Error::Held(_) | Error::NeedsLogin => DriverError::AuthFailed,
            e @ (Error::Busy | Error::CertChanged | Error::Unreachable | Error::Offline(_) | Error::NotFound(_) | Error::Status(_)) => {
                DriverError::Offline(e.to_string())
            }
            e @ Error::Bad(_) => DriverError::Other(e.to_string()),
        }
    }
}

/// One of Frigate's cameras, from `/api/config`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Camera {
    pub name: String,
    pub enabled: bool,
    pub audio: bool,
    /// Its go2rtc restream names: main first, sub (or main again).
    pub main: Option<String>,
    pub sub: Option<String>,
    pub detections: Vec<Detection>,
}

/// What `/api/config` says the hub needs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Config {
    pub cameras: Vec<Camera>,
    /// go2rtc's RTSP port (`go2rtc.rtsp.listen`, 8554 by default).
    pub rtsp_port: u16,
    /// go2rtc's RTSP login, when it has one.
    pub rtsp_login: Option<(String, String)>,
}

impl std::fmt::Display for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} cameras, restream on {}", self.cameras.len(), self.rtsp_port)
    }
}

/// What a label Frigate tracks or hears is, for the hub.
pub fn kind_of(label: &str) -> Option<Detection> {
    let l = label.to_ascii_lowercase();
    Some(match l.as_str() {
        "person" | "face" => Detection::Person,
        "car" | "truck" | "bus" | "motorcycle" | "bicycle" | "boat" | "license_plate" | "vehicle" => Detection::Vehicle,
        "dog" | "cat" | "bird" | "horse" | "animal" | "bear" | "deer" | "raccoon" | "fox" | "squirrel" | "rabbit" | "bark" | "purr"
        | "meow" => Detection::Pet,
        "crying" | "baby_cry" | "babbling" | "baby_crying" => Detection::Cry,
        "package" | "motion" => Detection::Motion,
        // Other things it tracks or hears (a speech, a smoke alarm): motion.
        _ => return Some(Detection::Motion),
    })
}

fn port_of(listen: &str) -> Option<u16> {
    listen.rsplit(':').next().and_then(|p| p.trim().parse().ok())
}

/// The config's cameras and restream, as the hub uses them.
pub fn read_config(v: &Value) -> Config {
    let go2rtc = &v["go2rtc"];
    let restreams: Vec<String> = go2rtc["streams"]
        .as_object()
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default();
    let rtsp_port = go2rtc["rtsp"]["listen"].as_str().and_then(port_of).unwrap_or(8554);
    let rtsp_login = match (go2rtc["rtsp"]["username"].as_str(), go2rtc["rtsp"]["password"].as_str()) {
        (Some(u), Some(p)) if !u.is_empty() => Some((u.to_string(), p.to_string())),
        _ => None,
    };
    let mut cameras: Vec<Camera> = v["cameras"]
        .as_object()
        .map(|m| {
            m.iter()
                .map(|(name, c)| {
                    let mut live: Vec<String> = c["live"]["streams"]
                        .as_object()
                        .map(|s| s.values().filter_map(|n| n.as_str().map(str::to_string)).collect())
                        .unwrap_or_else(|| vec![name.clone()]);
                    if live.is_empty() {
                        live.push(name.clone());
                    }
                    live.dedup();
                    let mut playable: Vec<String> = live.into_iter().filter(|n| restreams.contains(n)).collect();
                    let sub_name = format!("{name}_sub");
                    if restreams.contains(&sub_name) && !playable.contains(&sub_name) {
                        playable.push(sub_name);
                    }
                    let is_sub = |n: &String| n.ends_with("_sub") || n.to_ascii_lowercase().contains("sub");
                    let main = playable
                        .iter()
                        .find(|n| *n == name)
                        .or_else(|| playable.iter().find(|n| !is_sub(n)))
                        .or_else(|| playable.first())
                        .cloned();
                    let sub = playable
                        .iter()
                        .find(|n| is_sub(n) && Some(*n) != main.as_ref())
                        .or_else(|| playable.iter().find(|n| Some(*n) != main.as_ref()))
                        .cloned()
                        .or_else(|| main.clone());
                    let mut kinds: Vec<Detection> = vec![Detection::Motion];
                    let tracked: Vec<String> = c["objects"]["track"]
                        .as_array()
                        .map(|a| a.iter().filter_map(|l| l.as_str().map(str::to_string)).collect())
                        .unwrap_or_else(|| vec!["person".into()]);
                    for l in &tracked {
                        if let Some(k) = kind_of(l)
                            && !kinds.contains(&k)
                        {
                            kinds.push(k);
                        }
                    }
                    kinds.sort();
                    Camera {
                        name: name.clone(),
                        enabled: c["enabled"].as_bool().unwrap_or(true),
                        audio: c["audio"]["enabled"].as_bool().unwrap_or(false),
                        main,
                        sub,
                        detections: kinds,
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    cameras.sort_by(|a, b| a.name.cmp(&b.name));
    Config {
        cameras,
        rtsp_port,
        rtsp_login,
    }
}

/// One Frigate server, shared by its cameras.
pub struct Server {
    endpoint: Endpoint,
    user: String,
    password: String,
    key: String,
    trust: Trust,
    tls: Arc<rustls::ClientConfig>,
    http: reqwest::Client,
    guard: Arc<Guard>,
    timing: Timing,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    token: Option<String>,
    /// Frigate said its auth is off (`404` on the login).
    open: bool,
    config: Option<(tokio::time::Instant, Value)>,
}

impl std::fmt::Debug for Server {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Server")
            .field("base", &self.endpoint.base())
            .finish_non_exhaustive()
    }
}

/// The `frigate_token` cookie in a login's answer.
fn token_of(resp: &reqwest::Response) -> Option<String> {
    resp.headers().get_all(SET_COOKIE).iter().find_map(|v| {
        let s = v.to_str().ok()?;
        let (name, rest) = s.split_once('=')?;
        (name.trim() == "frigate_token").then(|| rest.split(';').next().unwrap_or_default().trim().to_string())
    })
}

impl Server {
    pub fn new(endpoint: Endpoint, user: &str, password: &str, trust: Trust, guard: Arc<Guard>, timing: Timing) -> Result<Self, Error> {
        let tls = Arc::new(trust.client_config().map_err(Error::Bad)?);
        let http = camstead_bridge::http_client(&trust, timing.request).map_err(Error::Bad)?;
        Ok(Self {
            key: login_key(&format!("{}://{}", endpoint.scheme.as_str(), endpoint.keep()), user, password),
            endpoint,
            user: user.to_string(),
            password: password.to_string(),
            trust,
            tls,
            http,
            guard,
            timing,
            state: Mutex::new(State::default()),
        })
    }

    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }

    pub fn trust(&self) -> &Trust {
        &self.trust
    }

    pub fn tls(&self) -> Arc<rustls::ClientConfig> {
        Arc::clone(&self.tls)
    }

    pub fn timing(&self) -> Timing {
        self.timing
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

    /// The password's one try (nothing without a password).
    async fn login(&self, state: &mut State) -> Result<(), Error> {
        if self.password.is_empty() || state.open {
            return Ok(());
        }
        self.guard.check(&self.key).map_err(|h| Error::Held(h.to_string()))?;
        let resp = self
            .http
            .post(format!("{}/api/login", self.endpoint.base()))
            .json(&json!({ "user": self.user, "password": self.password }))
            .send()
            .await
            .map_err(|e| self.transport(&e))?;
        match resp.status() {
            s if s.is_success() => {
                let token = token_of(&resp).ok_or_else(|| Error::Bad("the login gave no token".into()))?;
                self.guard.accepted(&self.key);
                debug!(frigate = %self.endpoint.base(), "Frigate: logged in");
                state.token = Some(token);
                Ok(())
            }
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
                info!(frigate = %self.endpoint.base(), "Frigate refused the login; not sending it again for 30 minutes");
                self.guard.refuse(&self.key);
                Err(Error::Refused)
            }
            // Authentication is off: nothing to send.
            StatusCode::NOT_FOUND => {
                state.open = true;
                Ok(())
            }
            StatusCode::TOO_MANY_REQUESTS => Err(Error::Busy),
            s => Err(Error::Status(s.as_u16())),
        }
    }

    /// The bearer token for a WebSocket or a call (logged in if needed).
    pub async fn token(&self) -> Result<Option<String>, Error> {
        let mut state = self.state.lock().await;
        if state.token.is_none() {
            self.login(&mut state).await?;
        }
        Ok(state.token.clone())
    }

    /// Forget the token (it was refused): the next call logs in again.
    pub async fn token_refused(&self, token: &str) {
        let mut state = self.state.lock().await;
        if state.token.as_deref() == Some(token) {
            state.token = None;
        }
    }

    /// Logs in now (the password's one try), unless a token is held.
    pub async fn check_login(&self) -> Result<(), Error> {
        let mut state = self.state.lock().await;
        if state.token.is_some() {
            return Ok(());
        }
        self.login(&mut state).await
    }

    /// A GET, logging in again once when Frigate refuses a token it gave.
    pub async fn get(&self, path: &str) -> Result<Bytes, Error> {
        for attempt in 0..2 {
            let token = self.token().await?;
            let mut req = self.http.get(format!("{}{path}", self.endpoint.base()));
            if let Some(t) = &token {
                req = req.header(AUTHORIZATION, format!("Bearer {t}"));
            }
            let resp = req.send().await.map_err(|e| self.transport(&e))?;
            let status = resp.status();
            debug!(frigate = %self.endpoint.base(), path = %path.split('?').next().unwrap_or(path), status = status.as_u16(), "Frigate API");
            match status {
                s if s.is_success() => return resp.bytes().await.map_err(|e| self.transport(&e)),
                StatusCode::UNAUTHORIZED if attempt == 0 && token.is_some() => {
                    self.token_refused(token.as_deref().unwrap_or_default()).await;
                    continue;
                }
                StatusCode::UNAUTHORIZED => {
                    return Err(if self.password.is_empty() {
                        Error::NeedsLogin
                    } else {
                        Error::Refused
                    });
                }
                StatusCode::NOT_FOUND => return Err(Error::NotFound(path.split('?').next().unwrap_or(path).to_string())),
                s => return Err(Error::Status(s.as_u16())),
            }
        }
        Err(Error::Refused)
    }

    /// `/api/config`, read again after `config_fresh`.
    pub async fn config(&self) -> Result<Config, Error> {
        {
            let state = self.state.lock().await;
            if let Some((at, v)) = &state.config
                && at.elapsed() < self.timing.config_fresh
            {
                return Ok(read_config(v));
            }
        }
        let body = self.get("/api/config").await?;
        let v: Value = serde_json::from_slice(&body).map_err(|_| Error::Bad("/api/config isn't JSON".into()))?;
        let config = read_config(&v);
        self.state.lock().await.config = Some((tokio::time::Instant::now(), v));
        Ok(config)
    }

    pub async fn snapshot(&self, camera: &str) -> Result<Bytes, Error> {
        let jpeg = self.get(&format!("/api/{camera}/latest.jpg?height=720")).await?;
        if !jpeg.starts_with(&[0xff, 0xd8]) {
            return Err(Error::Bad("the picture isn't a JPEG".into()));
        }
        Ok(jpeg)
    }
}

/// Whether Frigate answers at `ep` without a login: `/api/version`.
pub async fn version(ep: &Endpoint, trust: &Trust, timeout: Duration) -> Result<String, String> {
    let http = camstead_bridge::http_client(trust, timeout)?;
    let resp = http
        .get(format!("{}/api/version", ep.base()))
        .send()
        .await
        .map_err(|e| camstead_bridge::transport_error(&e))?;
    if !resp.status().is_success() {
        return Err(format!("/api/version answered {}", resp.status().as_u16()));
    }
    let text = resp.text().await.map_err(|e| camstead_bridge::transport_error(&e))?;
    let v = text.trim().trim_matches('"').to_string();
    if v.is_empty() || v.len() > 64 || !v.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        return Err("not Frigate's /api/version".into());
    }
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_config_s_cameras_and_restream() {
        let v = json!({
            "cameras": {
                "front_door": { "enabled": true, "audio": { "enabled": true },
                    "live": { "streams": { "Main Stream": "front_door", "Sub Stream": "front_door_sub" } },
                    "objects": { "track": ["person", "car", "dog"] } },
                "yard": { "enabled": true, "live": { "streams": { "yard": "yard" } } },
                "garage": { "enabled": true },
                "attic": { "enabled": false, "live": { "streams": { "attic": "attic" } } },
            },
            "go2rtc": { "streams": { "front_door": ["rtsp://x"], "front_door_sub": ["rtsp://y"], "yard": ["rtsp://z"], "yard_sub": ["rtsp://w"], "attic": ["rtsp://v"] },
                "rtsp": { "listen": ":19751", "username": "qa", "password": "pw" } }
        });
        let c = read_config(&v);
        assert_eq!((c.rtsp_port, c.rtsp_login.clone()), (19751, Some(("qa".into(), "pw".into()))));
        let names: Vec<&str> = c.cameras.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["attic", "front_door", "garage", "yard"]);
        let door = &c.cameras[1];
        assert_eq!(
            (door.main.as_deref(), door.sub.as_deref()),
            (Some("front_door"), Some("front_door_sub"))
        );
        assert_eq!(
            door.detections,
            [Detection::Motion, Detection::Person, Detection::Vehicle, Detection::Pet]
        );
        assert!(door.audio);
        let yard = &c.cameras[3];
        assert_eq!((yard.main.as_deref(), yard.sub.as_deref()), (Some("yard"), Some("yard_sub")));
        assert_eq!(yard.detections, [Detection::Motion, Detection::Person]);
        assert_eq!(c.cameras[2].main, None, "no restream for the garage");
        assert!(!c.cameras[0].enabled);
        let plain = read_config(&json!({ "cameras": {}, "go2rtc": {} }));
        assert_eq!((plain.rtsp_port, plain.rtsp_login), (8554, None));
        assert_eq!(kind_of("bark"), Some(Detection::Pet));
        assert_eq!(kind_of("speech"), Some(Detection::Motion));
    }
}
