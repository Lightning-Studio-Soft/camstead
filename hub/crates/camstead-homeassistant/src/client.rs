//! One Home Assistant server: its address, the long-lived access token, the
//! REST API (`/api/…`, `Authorization: Bearer`) and one WebSocket
//! connection its cameras share.
//!
//! **A refused token is sent once**, then held 30 minutes for that server
//! and token ([`camstead_bridge::Guard`]): with `http: ip_ban_enabled`
//! Home Assistant bans an address after `login_attempts_threshold` failed
//! logins, and a hub that kept trying would get itself banned. A `401`
//! over REST and `auth_invalid` on the WebSocket are both the token.

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use camstead_bridge::{Endpoint, Guard, Trust, login_key};
use camstead_core::driver::DriverError;
use reqwest::StatusCode;
use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE};
use serde_json::json;
use tokio::sync::Mutex;
use tracing::{debug, info};

use crate::ws::{Conn, WsTiming};

/// How long things take; tests shorten them.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    /// One REST request, to its last byte.
    pub request: Duration,
    pub ws: WsTiming,
    /// How long a refused token isn't sent again.
    pub hold: Duration,
    /// How long a press, or a sensor that was on for less, counts.
    pub pulse: Duration,
    /// A sensor stuck on ends by itself after this long.
    pub event_ttl: Duration,
    /// How long a live stream outlives its last viewer.
    pub linger: Duration,
    /// How long the first picture of a live stream may take.
    pub first_frame: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            request: Duration::from_secs(10),
            ws: WsTiming::default(),
            hold: camstead_bridge::guard::HOLD,
            pulse: Duration::from_secs(5),
            event_ttl: Duration::from_secs(10 * 60),
            linger: Duration::from_secs(10),
            first_frame: Duration::from_secs(15),
        }
    }
}

#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    /// Home Assistant refused the token, just now.
    #[error("Home Assistant refused the access token")]
    Refused,
    /// Refused earlier: not sent again yet.
    #[error("Home Assistant refused this access token; {0}")]
    Held(String),
    /// Home Assistant banned the hub's address (too many failed logins).
    #[error("Home Assistant banned the hub's address after failed logins: unban it in ip_bans.yaml")]
    Banned,
    #[error("nothing answers at that address")]
    Unreachable,
    #[error("the server's certificate changed since its cameras were added; add them again")]
    CertChanged,
    #[error("TLS failed")]
    Tls,
    #[error("Home Assistant doesn't have that ({0})")]
    NotFound(String),
    #[error("Home Assistant answered {0}")]
    Status(u16),
    #[error("Home Assistant: {code}: {message}")]
    Command { code: String, message: String },
    #[error("Home Assistant unreachable: {0}")]
    Offline(String),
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
            e @ (Error::Unreachable | Error::CertChanged | Error::Tls | Error::Offline(_) | Error::NotFound(_) | Error::Status(_)) => {
                DriverError::Offline(e.to_string())
            }
            e @ (Error::Command { .. } | Error::Bad(_)) => DriverError::Other(e.to_string()),
        }
    }
}

/// One server, shared by its cameras.
pub struct Server {
    endpoint: Endpoint,
    token: String,
    key: String,
    trust: Trust,
    tls: Arc<rustls::ClientConfig>,
    http: reqwest::Client,
    guard: Arc<Guard>,
    timing: Timing,
    conn: Mutex<Option<Arc<Conn>>>,
}

impl std::fmt::Debug for Server {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Server")
            .field("base", &self.endpoint.base())
            .finish_non_exhaustive()
    }
}

/// What `GET /api/config` says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Config {
    pub name: Option<String>,
    pub version: Option<String>,
}

impl Server {
    pub fn new(endpoint: Endpoint, token: &str, trust: Trust, guard: Arc<Guard>, timing: Timing) -> Result<Self, Error> {
        let tls = Arc::new(trust.client_config().map_err(Error::Bad)?);
        let http = camstead_bridge::http_client(&trust, timing.request).map_err(Error::Bad)?;
        Ok(Self {
            key: login_key(&endpoint.keep(), "", token),
            endpoint,
            token: token.to_string(),
            trust,
            tls,
            http,
            guard,
            timing,
            conn: Mutex::new(None),
        })
    }

    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }

    pub fn timing(&self) -> Timing {
        self.timing
    }

    pub fn trust(&self) -> &Trust {
        &self.trust
    }

    fn check(&self) -> Result<(), Error> {
        self.guard.check(&self.key).map_err(|h| Error::Held(h.to_string()))
    }

    fn refused(&self) {
        info!(server = %self.endpoint.base(), "Home Assistant refused the access token; not sending it again for 30 minutes");
        self.guard.refuse(&self.key);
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

    /// One REST call: its body and content type.
    pub async fn get(&self, path: &str) -> Result<(Bytes, String), Error> {
        self.check()?;
        let url = format!("{}{path}", self.endpoint.base());
        let resp = self
            .http
            .get(&url)
            .header(AUTHORIZATION, format!("Bearer {}", self.token))
            .header(ACCEPT, "application/json, image/jpeg")
            .send()
            .await
            .map_err(|e| self.transport(&e))?;
        let status = resp.status();
        let content_type = resp
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        let body = resp.bytes().await.map_err(|e| self.transport(&e))?;
        debug!(server = %self.endpoint.base(), path = %path.split('?').next().unwrap_or(path), status = status.as_u16(), "Home Assistant API");
        match status {
            s if s.is_success() => {
                self.guard.accepted(&self.key);
                Ok((body, content_type))
            }
            StatusCode::UNAUTHORIZED => {
                self.refused();
                Err(Error::Refused)
            }
            // Home Assistant answers a banned address 403.
            StatusCode::FORBIDDEN => Err(Error::Banned),
            StatusCode::NOT_FOUND => Err(Error::NotFound(path.split('?').next().unwrap_or(path).to_string())),
            s => Err(Error::Status(s.as_u16())),
        }
    }

    /// The server's name and version (`get_config` on the WebSocket, whose
    /// login is the token's one try).
    pub async fn config(&self) -> Result<Config, Error> {
        let conn = self.conn().await?;
        let config = conn.call(json!({ "type": "get_config" })).await?;
        Ok(Config {
            name: config["location_name"].as_str().map(str::to_string),
            version: config["version"]
                .as_str()
                .map(str::to_string)
                .or_else(|| Some(conn.version().to_string())),
        })
    }

    /// The WebSocket connection, opened (and logged in) if none is open.
    pub async fn conn(&self) -> Result<Arc<Conn>, Error> {
        let mut slot = self.conn.lock().await;
        if let Some(c) = slot.as_ref().filter(|c| !c.is_closed()) {
            return Ok(Arc::clone(c));
        }
        self.check()?;
        match Conn::open(&self.endpoint.ws_base(), &self.token, Arc::clone(&self.tls), self.timing.ws).await {
            Ok(c) => {
                self.guard.accepted(&self.key);
                let c = Arc::new(c);
                *slot = Some(Arc::clone(&c));
                Ok(c)
            }
            Err(Error::Refused) => {
                self.refused();
                Err(Error::Refused)
            }
            Err(e) if self.trust.refused() => {
                debug!("WebSocket: {e}");
                Err(Error::CertChanged)
            }
            Err(e) => Err(e),
        }
    }
}

/// Whether Home Assistant answers at `ep`, without the token (its
/// WebSocket's `auth_required`): the version it says.
pub async fn hello(ep: &Endpoint, trust: &Trust) -> Result<String, Error> {
    let tls = Arc::new(trust.client_config().map_err(Error::Bad)?);
    crate::ws::hello(&ep.ws_base(), tls, Duration::from_secs(5)).await
}
