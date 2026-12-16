//! Verkada's API key and its tokens (ADR 0073), from Verkada's API
//! documentation:
//!
//! - an organization's admin makes an **API key** in Verkada Command
//!   (Admin → API & Integrations), with the cameras' read permission and
//!   the streaming permission (live), for one region: the key works only
//!   there (`api.verkada.com`, `api.eu.…`, `api.au.…`, …);
//! - `POST /token` with the key (`x-api-key`) gives an **API token** for 30
//!   minutes, sent as `x-verkada-auth` on every other call;
//! - `GET /cameras/v1/footage/token` with the key gives the **streaming
//!   token** (a JWT) that goes in a stream's address.
//!
//! **Kept: the API key alone**, as each camera's password (sealed with the
//! phone's key in Phone only, ADR 0044), never logged. Both tokens live in
//! memory, made again from the key. Verkada counts 1,000 requests a minute
//! per organization; a `429` holds every call a while, doubling up to a
//! minute.

use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use camstead_core::driver::{DriverError, MakerCloudError};
use serde_json::Value;
use tokio::sync::broadcast;
use tokio::time::Instant;
use tracing::{debug, warn};
use url::Url;

/// The maker's name in the hub's errors and the log.
pub const MAKER: &str = "Verkada";
/// Every call: one that doesn't answer in this is the cloud down.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(12);
/// An API token lasts 30 minutes; it's made again after 25.
const TOKEN_LIFE: Duration = Duration::from_secs(25 * 60);
/// The streaming token: Verkada's `expiration`, at most 30 minutes, made
/// again a minute before.
const JWT_MAX: Duration = Duration::from_secs(30 * 60);
const JWT_MARGIN: Duration = Duration::from_secs(60);
/// The first hold after a `429`; each next one doubles, up to [`SLOW_MAX`].
const SLOW_FIRST: Duration = Duration::from_secs(5);
const SLOW_MAX: Duration = Duration::from_secs(60);

/// Verkada's regions (its service-regions page): an API key works in its
/// own only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Region {
    Us,
    /// The second US region.
    UsOhio,
    Eu,
    Au,
    Gov,
}

impl Region {
    /// In the order the hub tries them.
    pub const ALL: [Region; 5] = [Self::Us, Self::Eu, Self::Au, Self::UsOhio, Self::Gov];

    pub fn code(self) -> &'static str {
        match self {
            Self::Us => "us",
            Self::UsOhio => "oh",
            Self::Eu => "eu",
            Self::Au => "au",
            Self::Gov => "gov",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.code() == code)
    }

    fn host(self) -> &'static str {
        match self {
            Self::Us => "api.verkada.com",
            Self::UsOhio => "api.oh.verkada.com",
            Self::Eu => "api.eu.verkada.com",
            Self::Au => "api.au.verkada.com",
            Self::Gov => "api.verkadagov.com",
        }
    }
}

/// Verkada's API, or one stand-in for every region (the fake, QA).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cloud {
    Verkada,
    At(Url),
}

impl Cloud {
    /// Where `region`'s API answers.
    pub fn base(&self, region: Region) -> Url {
        match self {
            Self::Verkada => Url::parse(&format!("https://{}/", region.host())).expect("a host"),
            Self::At(base) => base.clone(),
        }
    }

    /// The regions worth trying (one, for a stand-in).
    pub fn regions(&self, first: Option<Region>) -> Vec<Region> {
        match self {
            Self::Verkada => {
                let mut v: Vec<Region> = first.into_iter().collect();
                v.extend(Region::ALL.into_iter().filter(|r| Some(*r) != first));
                v
            }
            Self::At(_) => vec![Region::Us],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AuthError {
    /// Verkada refused the API key (wrong, expired, deleted, or another
    /// region's).
    #[error("Verkada refused the API key")]
    Refused,
    #[error("Verkada asks the hub to slow down")]
    Slow,
    #[error("Verkada didn't answer: {0}")]
    Offline(String),
    #[error("Verkada: {0}")]
    Other(String),
}

/// A call to Verkada's API that failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ApiError {
    #[error(transparent)]
    Auth(AuthError),
    #[error("Verkada didn't answer: {0}")]
    Offline(String),
    /// `429`: over Verkada's rate limit; nothing is sent for a while.
    #[error("Verkada asks the hub to slow down")]
    Slow,
    #[error("Verkada doesn't have that")]
    NotFound,
    /// `403`: the key lacks a permission (the cameras', or streaming).
    #[error("the Verkada API key lacks the {0} permission")]
    Permission(String),
    #[error("Verkada answered {0}")]
    Status(u16),
    #[error("{0}")]
    Other(String),
}

impl From<AuthError> for DriverError {
    fn from(e: AuthError) -> Self {
        match e {
            AuthError::Refused => DriverError::AuthFailed,
            AuthError::Slow => DriverError::Offline("Verkada asks the hub to slow down; it tries again soon".into()),
            AuthError::Offline(m) => DriverError::maker(MAKER, MakerCloudError::Unreachable(m)),
            AuthError::Other(m) => DriverError::Other(m),
        }
    }
}

impl From<ApiError> for DriverError {
    fn from(e: ApiError) -> Self {
        match e {
            ApiError::Auth(a) => a.into(),
            ApiError::Offline(m) => DriverError::maker(MAKER, MakerCloudError::Unreachable(m)),
            ApiError::Slow => DriverError::Offline("Verkada asks the hub to slow down; it tries again soon".into()),
            ApiError::NotFound => DriverError::Offline("Verkada no longer has this camera".into()),
            e @ ApiError::Permission(_) => DriverError::Unsupported(e.to_string()),
            ApiError::Status(s) => DriverError::Other(format!("Verkada answered {s}")),
            ApiError::Other(m) => DriverError::Other(m),
        }
    }
}

/// An HTTPS client for Verkada's API: short timeouts, no redirects
/// followed, the hub's user agent, web PKI (Mozilla's roots on Android).
pub fn http_client() -> reqwest::Client {
    camstead_cloudkeys::http::client(REQUEST_TIMEOUT)
}

pub(crate) fn without_url(e: reqwest::Error) -> String {
    if e.is_timeout() {
        "no answer in time".into()
    } else if e.is_connect() {
        "no connection".into()
    } else {
        e.without_url().to_string()
    }
}

/// `POST /token` with `key`: an API token, or why not.
pub async fn token(http: &reqwest::Client, base: &Url, key: &str) -> Result<String, AuthError> {
    let r = http
        .post(base.join("token").expect("a path"))
        .header("x-api-key", key)
        .header("accept", "application/json")
        .send()
        .await
        .map_err(|e| AuthError::Offline(without_url(e)))?;
    match r.status().as_u16() {
        200..=299 => {}
        401 | 403 => return Err(AuthError::Refused),
        429 => return Err(AuthError::Slow),
        s if s >= 500 => return Err(AuthError::Offline(format!("Verkada answered {s}"))),
        s => return Err(AuthError::Other(format!("Verkada's token endpoint answered {s}"))),
    }
    let v: Value = r.json().await.map_err(|_| AuthError::Other("Verkada's token didn't read".into()))?;
    v["token"]
        .as_str()
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .ok_or_else(|| AuthError::Other("Verkada gave no token".into()))
}

/// An organization's sign-in, shared by its cameras.
pub struct Account {
    http: reqwest::Client,
    base: Url,
    org: String,
    region: Region,
    state: Mutex<State>,
    refreshing: tokio::sync::Mutex<()>,
    streaming: tokio::sync::Mutex<()>,
    updates: broadcast::Sender<String>,
}

struct State {
    key: String,
    token: Option<(String, Instant)>,
    jwt: Option<(String, Instant)>,
    /// Verkada refused the key: nothing is tried until another comes.
    revoked: bool,
    slow_until: Option<Instant>,
    slow_hold: Duration,
}

impl fmt::Debug for Account {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Account").field("region", &self.region).finish_non_exhaustive()
    }
}

impl Account {
    pub fn new(http: reqwest::Client, base: Url, org: &str, region: Region, key: &str, token: Option<String>) -> Arc<Self> {
        Arc::new(Self {
            http,
            base,
            org: org.trim().to_string(),
            region,
            state: Mutex::new(State {
                key: key.to_string(),
                token: token.map(|t| (t, Instant::now() + TOKEN_LIFE)),
                jwt: None,
                revoked: false,
                slow_until: None,
                slow_hold: SLOW_FIRST,
            }),
            refreshing: tokio::sync::Mutex::new(()),
            streaming: tokio::sync::Mutex::new(()),
            updates: broadcast::channel(8).0,
        })
    }

    pub fn org(&self) -> &str {
        &self.org
    }

    pub fn region(&self) -> Region {
        self.region
    }

    pub fn base(&self) -> &Url {
        &self.base
    }

    pub fn http(&self) -> &reqwest::Client {
        &self.http
    }

    /// The key (what the hub keeps; never logged).
    pub fn key(&self) -> String {
        self.state.lock().expect("poisoned").key.clone()
    }

    pub fn revoked(&self) -> bool {
        self.state.lock().expect("poisoned").revoked
    }

    /// Each new key, for the hub to store for the organization's cameras.
    pub fn login_updates(&self) -> broadcast::Receiver<String> {
        self.updates.subscribe()
    }

    /// A key given again (for this camera or another of the organization):
    /// the organization's, from now on.
    pub fn replace(&self, key: &str, token: Option<String>) {
        let changed = {
            let mut s = self.state.lock().expect("poisoned");
            let changed = s.key != key;
            if changed || s.revoked {
                s.key = key.to_string();
                s.token = token.map(|t| (t, Instant::now() + TOKEN_LIFE));
                s.jwt = None;
                s.revoked = false;
            }
            changed
        };
        if changed {
            let _ = self.updates.send(key.to_string());
        }
    }

    /// A stored key of another camera (a restore): taken when this one was
    /// refused.
    pub fn offer(&self, key: &str) {
        let mut s = self.state.lock().expect("poisoned");
        if s.revoked && s.key != key {
            s.key = key.to_string();
            s.token = None;
            s.jwt = None;
            s.revoked = false;
        }
    }

    pub(crate) fn slow_now(&self) -> Result<(), ApiError> {
        let s = self.state.lock().expect("poisoned");
        match s.slow_until {
            Some(t) if Instant::now() < t => Err(ApiError::Slow),
            _ => Ok(()),
        }
    }

    pub(crate) fn held_back(&self) {
        let mut s = self.state.lock().expect("poisoned");
        let hold = s.slow_hold;
        warn!(
            org_region = self.region.code(),
            "Verkada asked the hub to slow down; nothing is sent for {} s",
            hold.as_secs()
        );
        s.slow_until = Some(Instant::now() + hold);
        s.slow_hold = (hold * 2).min(SLOW_MAX);
    }

    fn answered(&self) {
        let mut s = self.state.lock().expect("poisoned");
        s.slow_hold = SLOW_FIRST;
    }

    fn refused(&self, key: &str) {
        let mut s = self.state.lock().expect("poisoned");
        if s.key == key && !s.revoked {
            warn!("Verkada no longer takes the organization's API key; give it again");
            s.revoked = true;
            s.token = None;
            s.jwt = None;
        }
    }

    /// An API token: the one held, else a new one from the key.
    pub async fn token(&self) -> Result<String, ApiError> {
        let valid = |s: &State| {
            s.token
                .as_ref()
                .filter(|(_, until)| Instant::now() < *until)
                .map(|(t, _)| t.clone())
        };
        {
            let s = self.state.lock().expect("poisoned");
            if s.revoked {
                return Err(ApiError::Auth(AuthError::Refused));
            }
            if let Some(t) = valid(&s) {
                return Ok(t);
            }
        }
        self.slow_now()?;
        let _turn = self.refreshing.lock().await;
        let key = {
            let s = self.state.lock().expect("poisoned");
            if let Some(t) = valid(&s) {
                return Ok(t);
            }
            s.key.clone()
        };
        match token(&self.http, &self.base, &key).await {
            Ok(t) => {
                debug!("a new Verkada API token");
                self.answered();
                let mut s = self.state.lock().expect("poisoned");
                if s.key == key {
                    s.token = Some((t.clone(), Instant::now() + TOKEN_LIFE));
                }
                Ok(t)
            }
            Err(AuthError::Refused) => {
                self.refused(&key);
                Err(ApiError::Auth(AuthError::Refused))
            }
            Err(AuthError::Slow) => {
                self.held_back();
                Err(ApiError::Slow)
            }
            Err(e) => Err(ApiError::Auth(e)),
        }
    }

    fn forget_token(&self, used: &str) {
        let mut s = self.state.lock().expect("poisoned");
        if s.token.as_ref().is_some_and(|(t, _)| t == used) {
            s.token = None;
        }
    }

    /// The streaming token: the one held while it's good, else a new one.
    /// `refused`: a token Verkada refused, made again only if it's still
    /// the one held (several streams refused at once make one new token).
    /// Verkada limits how many are alive at once, so one serves every
    /// stream of the organization.
    pub async fn streaming_token(&self, refused: Option<&str>) -> Result<String, ApiError> {
        let _turn = self.streaming.lock().await;
        let key = {
            let mut s = self.state.lock().expect("poisoned");
            if s.revoked {
                return Err(ApiError::Auth(AuthError::Refused));
            }
            if refused.is_some() && s.jwt.as_ref().map(|(j, _)| j.as_str()) == refused {
                s.jwt = None;
            }
            if let Some((j, _)) = s.jwt.as_ref().filter(|(_, until)| Instant::now() < *until) {
                return Ok(j.clone());
            }
            s.key.clone()
        };
        self.slow_now()?;
        let r = self
            .http
            .get(self.base.join("cameras/v1/footage/token").expect("a path"))
            .header("x-api-key", &key)
            .header("accept", "application/json")
            .send()
            .await
            .map_err(|e| ApiError::Offline(without_url(e)))?;
        match r.status().as_u16() {
            200..=299 => {}
            401 => {
                self.refused(&key);
                return Err(ApiError::Auth(AuthError::Refused));
            }
            403 => return Err(ApiError::Permission("streaming (live)".into())),
            429 => {
                self.held_back();
                return Err(ApiError::Slow);
            }
            s if s >= 500 => return Err(ApiError::Offline(format!("Verkada answered {s}"))),
            s => return Err(ApiError::Status(s)),
        }
        self.answered();
        let v: Value = r
            .json()
            .await
            .map_err(|_| ApiError::Other("Verkada's streaming token didn't read".into()))?;
        let jwt = v["jwt"]
            .as_str()
            .filter(|j| !j.is_empty())
            .ok_or_else(|| ApiError::Other("Verkada gave no streaming token".into()))?
            .to_string();
        let life = v["expiration"]
            .as_u64()
            .map(Duration::from_secs)
            .unwrap_or(JWT_MAX)
            .min(JWT_MAX)
            .saturating_sub(JWT_MARGIN)
            .max(Duration::from_secs(30));
        let mut s = self.state.lock().expect("poisoned");
        if s.key == key {
            s.jwt = Some((jwt.clone(), Instant::now() + life));
        }
        Ok(jwt)
    }

    /// `path` under the API.
    pub fn url(&self, path: &str) -> Result<Url, ApiError> {
        self.base.join(path).map_err(|_| ApiError::Other("a bad path".into()))
    }

    /// A GET on the API with the token; a `401` makes the token again and
    /// tries once more.
    pub async fn get(&self, url: Url, permission: &str) -> Result<reqwest::Response, ApiError> {
        for attempt in 0..2 {
            self.slow_now()?;
            let token = self.token().await?;
            let r = self
                .http
                .get(url.clone())
                .header("x-verkada-auth", &token)
                .header("accept", "application/json")
                .send()
                .await
                .map_err(|e| ApiError::Offline(without_url(e)))?;
            match r.status().as_u16() {
                401 if attempt == 0 => {
                    self.forget_token(&token);
                    continue;
                }
                401 => return Err(ApiError::Auth(AuthError::Refused)),
                403 => return Err(ApiError::Permission(permission.to_string())),
                404 => return Err(ApiError::NotFound),
                429 => {
                    self.held_back();
                    return Err(ApiError::Slow);
                }
                s if s >= 500 => return Err(ApiError::Offline(format!("Verkada answered {s}"))),
                s if s >= 400 => return Err(ApiError::Status(s)),
                _ => {
                    self.answered();
                    return Ok(r);
                }
            }
        }
        Err(ApiError::Auth(AuthError::Refused))
    }

    pub async fn json(&self, url: Url, permission: &str) -> Result<Value, ApiError> {
        let r = self.get(url, permission).await?;
        r.json()
            .await
            .map_err(|e| ApiError::Other(format!("Verkada's answer didn't read: {}", without_url(e))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regions_and_where_they_answer() {
        assert_eq!(Cloud::Verkada.base(Region::Us).as_str(), "https://api.verkada.com/");
        assert_eq!(Cloud::Verkada.base(Region::Eu).as_str(), "https://api.eu.verkada.com/");
        assert_eq!(Cloud::Verkada.base(Region::Gov).as_str(), "https://api.verkadagov.com/");
        let order = Cloud::Verkada.regions(Some(Region::Au));
        assert_eq!(order[0], Region::Au);
        assert_eq!(order.len(), 5);
        let fake = Cloud::At(Url::parse("http://127.0.0.1:19620/").unwrap());
        assert_eq!(fake.regions(Some(Region::Eu)), vec![Region::Us]);
        assert_eq!(fake.base(Region::Eu).as_str(), "http://127.0.0.1:19620/");
        for r in Region::ALL {
            assert_eq!(Region::from_code(r.code()), Some(r));
        }
    }

    #[test]
    fn errors_map_to_the_hubs() {
        assert_eq!(DriverError::from(AuthError::Refused), DriverError::AuthFailed);
        assert!(matches!(
            DriverError::from(ApiError::Permission("streaming (live)".into())),
            DriverError::Unsupported(m) if m.contains("streaming")
        ));
        assert!(matches!(
            DriverError::from(ApiError::Offline("x".into())),
            DriverError::MakerCloud {
                error: MakerCloudError::Unreachable(_),
                ..
            }
        ));
        let a = Account::new(
            reqwest::Client::new(),
            Url::parse("https://api.verkada.com/").unwrap(),
            "org",
            Region::Us,
            "k-secret",
            None,
        );
        assert!(!format!("{a:?}").contains("k-secret"));
    }
}
