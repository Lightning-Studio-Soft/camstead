//! One console's Protect Integration API: HTTPS to its pinned certificate,
//! the API key in `X-API-KEY`, requests spaced out, and the refused-key
//! guard.
//!
//! **A refused key is sent once, and not again for half an hour.** A `401`
//! or `403` from the integration API is the key (keys have no scopes: there
//! is no read-only key), so the [`Guard`] remembers it by console and a
//! hash of the key, and every later call with it, from any camera of that
//! console, fails at once without reaching the console. A new key (the
//! owner's `PUT …/password`) is tried. The hub's own loops (the event loop
//! asks again every minute after `auth_failed`) therefore never become a
//! retry loop against the console.
//!
//! **Requests are spaced** ([`Timing::spacing`], 125 ms by default): the
//! integration API answers about ten requests a second per key
//! (`RateLimit-Policy`, measured by uiprotect, MIT) and its WebSockets
//! count against the same budget. A `429` is answered as the console being
//! busy, not retried.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use camstead_core::driver::DriverError;
use reqwest::header::{ACCEPT, CONTENT_TYPE};
use reqwest::{Method, StatusCode};
use serde::de::DeserializeOwned;
use sha2::{Digest, Sha256};
use tokio::time::Instant;
use tracing::debug;

use crate::tls::{self, Pin};

/// Where the integration API lives on a console.
pub const API_PREFIX: &str = "/proxy/protect/integration";

/// How long things take; tests shorten them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timing {
    /// One API request, to its last byte.
    pub request: Duration,
    /// A refused key isn't sent again for this long.
    pub hold: Duration,
    /// How long a ring, or an event that arrived already ended, counts as
    /// active.
    pub pulse: Duration,
    /// An event whose end never came ends by itself after this long.
    pub event_ttl: Duration,
    /// A ping on each WebSocket this often (UniFi OS's proxy closes a
    /// WebSocket idle for 10 minutes).
    pub ping: Duration,
    /// A WebSocket that sent nothing, not even a pong, for this long is dead.
    pub stall: Duration,
    /// The least time between two requests to one console.
    pub spacing: Duration,
    /// How often a subscribed camera's RTSP links are read again (they
    /// change when RTSP is turned off and on in Protect).
    pub streams_check: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            request: Duration::from_secs(10),
            hold: Duration::from_secs(30 * 60),
            pulse: Duration::from_secs(5),
            event_ttl: Duration::from_secs(5 * 60),
            ping: Duration::from_secs(30),
            stall: Duration::from_secs(75),
            spacing: Duration::from_millis(125),
            streams_check: Duration::from_secs(10 * 60),
        }
    }
}

/// The console's address: `host` or `host:port` as the owner typed it
/// (UniFi OS answers HTTPS on 443).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Endpoint {
    pub host: String,
    pub port: u16,
}

impl Endpoint {
    /// `192.168.1.1`, `192.168.1.1:443`, `[fd00::1]:443`, `unifi.local`.
    pub fn parse(raw: &str) -> Self {
        let raw = raw.trim().trim_start_matches("https://").trim_end_matches('/');
        if let Some(rest) = raw.strip_prefix('[') {
            let (host, after) = rest.split_once(']').unwrap_or((rest, ""));
            let port = after.strip_prefix(':').and_then(|p| p.parse().ok()).unwrap_or(443);
            return Self {
                host: host.to_string(),
                port,
            };
        }
        match raw.rsplit_once(':') {
            Some((h, p)) if !h.contains(':') => match p.parse() {
                Ok(port) => Self { host: h.to_string(), port },
                Err(_) => Self {
                    host: raw.to_string(),
                    port: 443,
                },
            },
            _ => Self {
                host: raw.to_string(),
                port: 443,
            },
        }
    }

    /// The host as it goes in a URL (an IPv6 address in brackets).
    pub fn url_host(&self) -> String {
        url_host(&self.host)
    }

    /// `https://host[:port]`.
    pub fn base(&self) -> String {
        if self.port == 443 {
            format!("https://{}", self.url_host())
        } else {
            format!("https://{}:{}", self.url_host(), self.port)
        }
    }

    /// `wss://host[:port]`.
    pub fn ws_base(&self) -> String {
        if self.port == 443 {
            format!("wss://{}", self.url_host())
        } else {
            format!("wss://{}:{}", self.url_host(), self.port)
        }
    }
}

/// `host` as it goes in a URL.
pub fn url_host(host: &str) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_string()
    }
}

#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    /// The console refused the API key, just now.
    #[error("the console refused the API key")]
    Refused,
    /// Refused earlier: not sent again yet.
    #[error("the console refused this API key {ago_secs} s ago; not sending it again for {left_secs} s")]
    Held { ago_secs: u64, left_secs: u64 },
    /// Nothing listens there (connection refused, no route).
    #[error("nothing answers at {0}")]
    Unreachable(String),
    #[error("console unreachable: {0}")]
    Offline(String),
    /// The console's certificate isn't the one pinned when the camera was
    /// added (a new console at the address, or a certificate the owner put
    /// on it).
    #[error("the console's certificate changed since the camera was added; add the camera again")]
    CertChanged,
    /// `404`: no such camera (removed from Protect), or no such route (a
    /// Protect too old for it).
    #[error("the console doesn't have that ({0})")]
    NotFound(String),
    /// `429`: the console asks the hub to slow down.
    #[error("the console is busy (too many requests)")]
    Busy,
    /// `503` on a camera's call: Protect can't reach the camera.
    #[error("the console can't reach the camera")]
    CameraOffline,
    #[error("the console answered {status}: {message}")]
    Status { status: u16, message: String },
    #[error("unexpected answer: {0}")]
    Bad(String),
}

impl Error {
    pub fn is_auth(&self) -> bool {
        matches!(self, Error::Refused | Error::Held { .. })
    }
}

impl From<Error> for DriverError {
    fn from(e: Error) -> Self {
        match e {
            Error::Refused | Error::Held { .. } => DriverError::AuthFailed,
            e @ (Error::Unreachable(_)
            | Error::Offline(_)
            | Error::CertChanged
            | Error::Busy
            | Error::CameraOffline
            | Error::NotFound(_)) => DriverError::Offline(e.to_string()),
            e @ (Error::Status { .. } | Error::Bad(_)) => DriverError::Other(e.to_string()),
        }
    }
}

/// Keys a console refused, with when. Shared by every console the factory
/// made.
#[derive(Debug, Default)]
pub struct Guard {
    refused: Mutex<HashMap<String, Instant>>,
}

impl Guard {
    fn check(&self, key: &str, hold: Duration) -> Result<(), Error> {
        let now = Instant::now();
        if let Some(at) = self.refused.lock().expect("poisoned").get(key).copied() {
            let left = hold.saturating_sub(now.saturating_duration_since(at));
            if !left.is_zero() {
                return Err(Error::Held {
                    ago_secs: now.saturating_duration_since(at).as_secs(),
                    left_secs: left.as_secs(),
                });
            }
        }
        Ok(())
    }

    fn refuse(&self, key: &str) {
        self.refused.lock().expect("poisoned").insert(key.to_string(), Instant::now());
    }

    fn accepted(&self, key: &str) {
        self.refused.lock().expect("poisoned").remove(key);
    }

    /// Keys held now (tests).
    pub fn held(&self) -> usize {
        self.refused.lock().expect("poisoned").len()
    }
}

/// The key a console and API key are remembered by: never the key itself.
pub fn login_key(endpoint: &Endpoint, api_key: &str) -> String {
    let hash = hex::encode(Sha256::digest(api_key.as_bytes()));
    format!("{}:{}|{}", endpoint.host, endpoint.port, &hash[..16])
}

/// One console's integration API, shared by its cameras.
pub struct Client {
    endpoint: Endpoint,
    base: String,
    api_key: String,
    login_key: String,
    pin: Arc<Pin>,
    tls: Arc<rustls::ClientConfig>,
    http: reqwest::Client,
    guard: Arc<Guard>,
    timing: Timing,
    /// When the next request may go.
    next: tokio::sync::Mutex<Instant>,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client").field("base", &self.base).finish_non_exhaustive()
    }
}

impl Client {
    pub fn new(endpoint: Endpoint, api_key: &str, pin: Option<String>, guard: Arc<Guard>, timing: Timing) -> Result<Self, Error> {
        let pin = Arc::new(Pin::new(pin));
        let tls = Arc::new(tls::client_config(Arc::clone(&pin)).map_err(Error::Bad)?);
        let http = reqwest::Client::builder()
            .tls_backend_preconfigured((*tls).clone())
            .connect_timeout(Duration::from_secs(5))
            .timeout(timing.request)
            // The console's own redirects (a login page) never carry the key on.
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| Error::Bad(format!("http client: {e}")))?;
        Ok(Self {
            base: endpoint.base(),
            login_key: login_key(&endpoint, api_key),
            endpoint,
            api_key: api_key.to_string(),
            pin,
            tls,
            http,
            guard,
            timing,
            next: tokio::sync::Mutex::new(Instant::now()),
        })
    }

    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }

    pub fn timing(&self) -> Timing {
        self.timing
    }

    /// The certificate pinned (learnt on the first connection).
    pub fn pin(&self) -> Option<String> {
        self.pin.current()
    }

    pub(crate) fn tls(&self) -> Arc<rustls::ClientConfig> {
        Arc::clone(&self.tls)
    }

    pub(crate) fn api_key(&self) -> &str {
        &self.api_key
    }

    /// A connection was refused for another certificate than the pinned one.
    pub(crate) fn pin_refused(&self) -> bool {
        self.pin.refused()
    }

    /// Fails at once while the key is held.
    pub(crate) fn check_guard(&self) -> Result<(), Error> {
        self.guard.check(&self.login_key, self.timing.hold)
    }

    pub(crate) fn refused(&self) {
        self.guard.refuse(&self.login_key);
    }

    pub(crate) fn accepted(&self) {
        self.guard.accepted(&self.login_key);
    }

    /// Waits for this console's next request slot.
    pub(crate) async fn pace(&self) {
        let mut next = self.next.lock().await;
        let now = Instant::now();
        if *next > now {
            tokio::time::sleep_until(*next).await;
        }
        *next = Instant::now() + self.timing.spacing;
    }

    /// A transport failure, told apart.
    fn transport(&self, e: &reqwest::Error) -> Error {
        if self.pin.refused() {
            Error::CertChanged
        } else if e.is_connect() {
            Error::Unreachable(self.base.clone())
        } else if e.is_timeout() {
            Error::Offline("the console didn't answer in time".into())
        } else {
            Error::Offline("the connection to the console failed".into())
        }
    }

    /// One request to `path` (under [`API_PREFIX`]), its answer's bytes and
    /// content type.
    pub async fn send(&self, method: Method, path: &str, json: Option<&serde_json::Value>) -> Result<(Bytes, String), Error> {
        self.check_guard()?;
        self.pace().await;
        let url = format!("{}{API_PREFIX}{path}", self.base);
        let mut req = self
            .http
            .request(method.clone(), &url)
            .header("X-API-KEY", &self.api_key)
            .header(ACCEPT, "application/json, image/jpeg");
        if let Some(body) = json {
            req = req.json(body);
        }
        let resp = req.send().await.map_err(|e| self.transport(&e))?;
        let status = resp.status();
        let content_type = resp
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        let body = resp.bytes().await.map_err(|e| self.transport(&e))?;
        debug!(console = %self.endpoint.host, %method, path = %path_for_log(path), status = status.as_u16(), "Protect API");
        if status.is_success() {
            self.accepted();
            return Ok((body, content_type));
        }
        Err(self.status_error(status, &body))
    }

    fn status_error(&self, status: StatusCode, body: &[u8]) -> Error {
        let message = serde_json::from_slice::<serde_json::Value>(body)
            .ok()
            .and_then(|v| v["error"].as_str().map(str::to_string))
            .unwrap_or_default();
        match status.as_u16() {
            401 | 403 => {
                self.refused();
                Error::Refused
            }
            404 => Error::NotFound(if message.is_empty() { "404".into() } else { message }),
            429 => Error::Busy,
            503 => Error::CameraOffline,
            s => Error::Status { status: s, message },
        }
    }

    pub async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, Error> {
        let (body, _) = self.send(Method::GET, path, None).await?;
        serde_json::from_slice(&body).map_err(|e| Error::Bad(format!("{}: {e}", path_for_log(path))))
    }

    pub async fn post<T: DeserializeOwned>(&self, path: &str, json: &serde_json::Value) -> Result<T, Error> {
        let (body, _) = self.send(Method::POST, path, Some(json)).await?;
        serde_json::from_slice(&body).map_err(|e| Error::Bad(format!("{}: {e}", path_for_log(path))))
    }

    /// A POST answered with no body (`204`).
    pub async fn post_empty(&self, path: &str) -> Result<(), Error> {
        self.send(Method::POST, path, None).await.map(|_| ())
    }
}

/// A path as logs show it: camera ids are fine, nothing secret is in paths.
fn path_for_log(path: &str) -> &str {
    path.split('?').next().unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_as_typed() {
        assert_eq!(
            Endpoint::parse("192.168.1.1"),
            Endpoint {
                host: "192.168.1.1".into(),
                port: 443
            }
        );
        assert_eq!(Endpoint::parse("192.168.1.1:8443").port, 8443);
        assert_eq!(Endpoint::parse("https://unifi.local/").host, "unifi.local");
        let v6 = Endpoint::parse("[fd00::1]:7443");
        assert_eq!((v6.host.as_str(), v6.port), ("fd00::1", 7443));
        assert_eq!(v6.base(), "https://[fd00::1]:7443");
        assert_eq!(Endpoint::parse("10.0.0.1").base(), "https://10.0.0.1");
        assert_eq!(Endpoint::parse("10.0.0.1:18700").ws_base(), "wss://10.0.0.1:18700");
    }

    #[test]
    fn keys_are_remembered_by_a_hash() {
        let ep = Endpoint::parse("10.0.0.1");
        let k = login_key(&ep, "secret-key");
        assert!(!k.contains("secret-key"));
        assert_ne!(k, login_key(&ep, "another-key"));
        assert!(k.starts_with("10.0.0.1:443|"));
    }

    #[tokio::test(start_paused = true)]
    async fn a_refused_key_is_held_then_tried_again() {
        let g = Guard::default();
        let hold = Duration::from_secs(1800);
        assert!(g.check("k", hold).is_ok());
        g.refuse("k");
        assert!(matches!(g.check("k", hold), Err(Error::Held { .. })));
        assert!(g.check("other", hold).is_ok(), "another key is tried");
        tokio::time::advance(Duration::from_secs(1801)).await;
        assert!(g.check("k", hold).is_ok());
        g.refuse("k");
        g.accepted("k");
        assert!(g.check("k", hold).is_ok());
    }

    #[test]
    fn refusals_are_auth_failures_and_the_rest_offline() {
        assert_eq!(DriverError::from(Error::Refused), DriverError::AuthFailed);
        assert_eq!(
            DriverError::from(Error::Held { ago_secs: 1, left_secs: 2 }),
            DriverError::AuthFailed
        );
        assert!(matches!(DriverError::from(Error::CertChanged), DriverError::Offline(m) if m.contains("add the camera again")));
        assert!(matches!(DriverError::from(Error::Busy), DriverError::Offline(_)));
    }
}
