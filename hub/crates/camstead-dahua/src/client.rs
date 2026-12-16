//! The HTTP client one device's cameras share: one login, the camera's
//! digest answered as it asks, one short request at a time, and the
//! lockout guard.
//!
//! **A refused login is tried once, and not again for half an hour.** Dahua
//! locks the source address after a few failed logins (the HTTP API's
//! example: 3 tries, 1800 s, `General.LockLoginTimes` /
//! `LoginFailLockTime`), and every camera on that device then goes dark,
//! the working ones too. So:
//!
//! - A `401` to a challenge this request just got (a fresh nonce, `nc=1`)
//!   is the password: no second try. A `401` to a challenge kept from an
//!   earlier request is tried once more with the new one only when the
//!   nonce changed or is `stale` (cameras that reissue a nonce on every
//!   request, measured by rroller/dahua); the same nonce, not stale, is the
//!   password too.
//! - A `403` to the first call of a login (`Opts::verify`, the identity
//!   read when a camera is added or connects again) is a refusal as well:
//!   the HTTP API answers a wrong digest with `403`. After a login worked,
//!   a `403` is an account that may not do that one thing.
//! - A refusal is remembered by host, user and password ([`Guard`]): every
//!   later call with that login, from any camera of the device, fails at
//!   once for [`Timing::hold`] without reaching the camera. A new password
//!   (a new login) is tried. An answer that says the account is locked
//!   holds every login to that address.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use camstead_core::driver::DriverError;
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE, HeaderMap, WWW_AUTHENTICATE};
use reqwest::{Method, Response, StatusCode};
use sha2::{Digest, Sha256};
use tokio::time::Instant;
use tracing::{debug, warn};

use crate::digest::{self, Scheme};
use crate::kv::{self, Table};

/// How long things take; tests shorten them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timing {
    /// One CGI request, to its last byte.
    pub request: Duration,
    /// The event stream's `heartbeat=` (seconds).
    pub heartbeat: u32,
    /// The event stream is dead after this long without a byte.
    pub stall: Duration,
    /// How long a `Pulse` event (a ring, a line crossed) counts as active.
    pub pulse: Duration,
    /// A refused login isn't tried again for this long (Dahua's lock: 30 min).
    pub hold: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            request: Duration::from_secs(10),
            heartbeat: 5,
            stall: Duration::from_secs(20),
            pulse: Duration::from_secs(5),
            hold: Duration::from_secs(30 * 60),
        }
    }
}

/// Where the camera's web server is: `host` or `host:port` as the owner
/// typed it, HTTP unless it turned out to be HTTPS.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Endpoint {
    pub https: bool,
    pub host: String,
    pub port: Option<u16>,
}

impl Endpoint {
    /// `192.168.1.20` or `192.168.1.20:8080`.
    pub fn parse(host: &str) -> Self {
        let host = host.trim();
        match host.rsplit_once(':') {
            Some((h, p)) if !h.contains(':') => match p.parse() {
                Ok(port) => Self {
                    https: port == 443,
                    host: h.to_string(),
                    port: Some(port),
                },
                Err(_) => Self::plain(host),
            },
            _ => Self::plain(host),
        }
    }

    fn plain(host: &str) -> Self {
        Self {
            https: false,
            host: host.to_string(),
            port: None,
        }
    }

    /// The same address over HTTPS (the camera's HTTP port is off).
    pub fn over_https(&self) -> Self {
        Self {
            https: true,
            host: self.host.clone(),
            port: self.port.filter(|p| *p != 80),
        }
    }

    pub fn base(&self) -> String {
        let scheme = if self.https { "https" } else { "http" };
        match self.port {
            Some(p) => format!("{scheme}://{}:{p}", self.host),
            None => format!("{scheme}://{}", self.host),
        }
    }

    pub fn port(&self) -> u16 {
        self.port.unwrap_or(if self.https { 443 } else { 80 })
    }
}

#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    /// The camera refused this login, just now.
    #[error("the camera refused the login")]
    Refused,
    /// Refused earlier: not tried again yet.
    #[error("the camera refused this login {ago_secs} s ago; not trying again for {left_secs} s")]
    Held { ago_secs: u64, left_secs: u64 },
    /// The camera said logins are locked (too many failed ones).
    #[error("the camera locked out logins from this address; not trying again for {left_secs} s")]
    Locked { left_secs: u64 },
    /// A challenge no password can answer (an unknown scheme or algorithm).
    #[error("the camera asks for a login this driver can't answer: {0}")]
    Unanswerable(String),
    /// Nothing listens there (connection refused, no route).
    #[error("nothing answers at {0}")]
    Unreachable(String),
    #[error("camera unreachable: {0}")]
    Offline(String),
    /// `404`/`501`: no such CGI here (off, or not this model).
    #[error("the camera doesn't have that ({0})")]
    NotFound(u16),
    /// `403` after a login that works: the account may not do that.
    #[error("the camera's account may not do that")]
    Forbidden,
    #[error("the camera answered {0}")]
    Status(u16),
    /// `200` with `Error`: understood and declined.
    #[error("the camera declined the change")]
    Declined,
    #[error("unexpected answer: {0}")]
    Bad(String),
}

impl Error {
    pub fn is_auth(&self) -> bool {
        matches!(self, Error::Refused | Error::Held { .. } | Error::Locked { .. })
    }
}

impl From<Error> for DriverError {
    fn from(e: Error) -> Self {
        match e {
            Error::Refused | Error::Held { .. } | Error::Locked { .. } => DriverError::AuthFailed,
            Error::Unanswerable(m) => DriverError::Unsupported(m),
            Error::Unreachable(m) | Error::Offline(m) => DriverError::Offline(m),
            Error::NotFound(_) => DriverError::Unsupported("the camera doesn't have that".into()),
            Error::Forbidden => DriverError::Unsupported("the camera's account may not do that".into()),
            Error::Declined => DriverError::Other("the camera declined the change".into()),
            e @ (Error::Status(_) | Error::Bad(_)) => DriverError::Other(e.to_string()),
        }
    }
}

/// Logins a camera refused, and addresses it locked, with when. Shared by
/// every device the factory made.
#[derive(Debug, Default)]
pub struct Guard {
    refused: Mutex<HashMap<String, Instant>>,
    locked: Mutex<HashMap<String, Instant>>,
}

impl Guard {
    fn check(&self, login: &str, host: &str, hold: Duration) -> Result<(), Error> {
        let now = Instant::now();
        let left = |at: Instant| hold.saturating_sub(now.saturating_duration_since(at));
        if let Some(at) = self.locked.lock().expect("poisoned").get(host).copied()
            && !left(at).is_zero()
        {
            return Err(Error::Locked {
                left_secs: left(at).as_secs(),
            });
        }
        if let Some(at) = self.refused.lock().expect("poisoned").get(login).copied()
            && !left(at).is_zero()
        {
            return Err(Error::Held {
                ago_secs: now.saturating_duration_since(at).as_secs(),
                left_secs: left(at).as_secs(),
            });
        }
        Ok(())
    }

    fn refuse(&self, login: &str) {
        self.refused.lock().expect("poisoned").insert(login.to_string(), Instant::now());
    }

    fn lock(&self, host: &str) {
        self.locked.lock().expect("poisoned").insert(host.to_string(), Instant::now());
    }

    fn accepted(&self, login: &str, host: &str) {
        self.refused.lock().expect("poisoned").remove(login);
        self.locked.lock().expect("poisoned").remove(host);
    }
}

#[derive(Debug, Default)]
struct Auth {
    scheme: Option<Scheme>,
    /// Uses of the current nonce.
    nc: u32,
}

/// How to send one request.
#[derive(Debug, Clone, Copy, Default)]
pub struct Opts {
    /// The first call of a login: a `403` is a refusal too.
    pub verify: bool,
    /// A stream (the event attach): no overall time limit.
    pub long: bool,
}

/// What a request carries.
#[derive(Debug, Clone)]
pub struct Body {
    pub content_type: &'static str,
    pub bytes: Vec<u8>,
}

pub struct Client {
    endpoint: Endpoint,
    base: String,
    username: String,
    password: String,
    /// host:port, for the address-wide lock.
    host_key: String,
    /// host:port, user and a hash of the password: never the password.
    login_key: String,
    http: reqwest::Client,
    long: reqwest::Client,
    auth: Mutex<Auth>,
    turn: tokio::sync::Semaphore,
    guard: Arc<Guard>,
    timing: Timing,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client").field("base", &self.base).finish_non_exhaustive()
    }
}

/// The key a login is remembered by.
pub fn login_key(endpoint: &Endpoint, username: &str, password: &str) -> String {
    let hash = hex::encode(Sha256::digest(format!("{username}\u{0}{password}").as_bytes()));
    format!("{}:{}|{username}|{}", endpoint.host, endpoint.port(), &hash[..16])
}

fn status_error(s: StatusCode) -> Error {
    match s.as_u16() {
        404 | 501 => Error::NotFound(s.as_u16()),
        403 => Error::Forbidden,
        n => Error::Status(n),
    }
}

fn transport(e: &reqwest::Error, base: &str) -> Error {
    if e.is_connect() {
        Error::Unreachable(base.to_string())
    } else if e.is_timeout() {
        Error::Offline("the camera didn't answer in time".into())
    } else {
        Error::Offline("the connection to the camera failed".into())
    }
}

fn challenges(headers: &HeaderMap) -> Option<Scheme> {
    digest::choose(headers.get_all(WWW_AUTHENTICATE).iter().filter_map(|v| v.to_str().ok()))
}

/// The path and query as they go on the wire: what Digest signs (a URL with
/// `[0]` in it must be signed as sent).
fn wire_uri(url: &reqwest::Url) -> String {
    match url.query() {
        Some(q) => format!("{}?{q}", url.path()),
        None => url.path().to_string(),
    }
}

fn cnonce() -> String {
    format!("{:016x}", rand::random::<u64>())
}

/// Whether a refusal's text says the account is locked.
fn says_locked(body: &str) -> bool {
    body.to_ascii_lowercase().contains("lock")
}

impl Client {
    pub fn new(endpoint: Endpoint, username: &str, password: &str, guard: Arc<Guard>, timing: Timing) -> Result<Self, Error> {
        let build = |b: reqwest::ClientBuilder| b.build().map_err(|e| Error::Bad(format!("http client: {e}")));
        // Cameras on the home network: self-signed when they're https. No
        // redirects: a login doesn't follow one.
        let common = || {
            reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(5))
                .tls_danger_accept_invalid_certs(true)
                .redirect(reqwest::redirect::Policy::none())
        };
        let http = build(common().timeout(timing.request))?;
        let long = build(common().pool_max_idle_per_host(0))?;
        Ok(Self {
            base: endpoint.base(),
            host_key: format!("{}:{}", endpoint.host, endpoint.port()),
            login_key: login_key(&endpoint, username, password),
            endpoint,
            username: username.to_string(),
            password: password.to_string(),
            http,
            long,
            auth: Mutex::new(Auth::default()),
            turn: tokio::sync::Semaphore::new(1),
            guard,
            timing,
        })
    }

    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }

    pub fn credentials(&self) -> (&str, &str) {
        (&self.username, &self.password)
    }

    pub fn timing(&self) -> Timing {
        self.timing
    }

    fn url(&self, pq: &str) -> Result<reqwest::Url, Error> {
        reqwest::Url::parse(&format!("{}{pq}", self.base)).map_err(|_| Error::Bad(format!("a bad address: {pq}")))
    }

    /// The `Authorization` for `method uri` with what's known, and the nonce
    /// it used.
    fn header(&self, method: &Method, uri: &str) -> (Option<String>, Option<String>) {
        let mut auth = self.auth.lock().expect("poisoned");
        match auth.scheme.clone() {
            None => (None, None),
            Some(Scheme::Basic) => (Some(digest::basic(&self.username, &self.password)), None),
            Some(Scheme::Digest(c)) => {
                auth.nc = auth.nc.saturating_add(1);
                let h = digest::authorization(&c, method.as_str(), uri, &self.username, &self.password, auth.nc, &cnonce());
                (h, Some(c.nonce))
            }
        }
    }

    fn learn(&self, scheme: Scheme) {
        let mut auth = self.auth.lock().expect("poisoned");
        auth.scheme = Some(scheme);
        auth.nc = 0;
    }

    fn scheme_is_basic(&self) -> bool {
        matches!(self.auth.lock().expect("poisoned").scheme, Some(Scheme::Basic))
    }

    async fn send_once(
        &self,
        method: &Method,
        url: reqwest::Url,
        auth: Option<&str>,
        body: Option<&Body>,
        long: bool,
    ) -> Result<Response, Error> {
        let client = if long { &self.long } else { &self.http };
        let mut rb = client.request(method.clone(), url);
        if let Some(a) = auth {
            rb = rb.header(AUTHORIZATION, a);
        }
        if let Some(b) = body {
            rb = rb.header(CONTENT_TYPE, b.content_type).body(b.bytes.clone());
        }
        rb.send().await.map_err(|e| transport(&e, &self.base))
    }

    /// The camera said no to this login: remember it (or the lock) and say so.
    async fn refused(&self, resp: Response) -> Error {
        let body = tokio::time::timeout(Duration::from_secs(2), resp.text())
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or_default();
        let minutes = self.timing.hold.as_secs() / 60;
        if says_locked(&body) {
            self.guard.lock(&self.host_key);
            warn!(
                camera = %self.endpoint.host,
                "the camera locked out logins from the hub (too many failed ones); not trying any login there for {minutes} min"
            );
            Error::Locked {
                left_secs: self.timing.hold.as_secs(),
            }
        } else {
            self.guard.refuse(&self.login_key);
            warn!(
                camera = %self.endpoint.host,
                "the camera refused the login; not trying it again for {minutes} min (Dahua locks the hub out after a few failed logins)"
            );
            Error::Refused
        }
    }

    /// A refused login is held: say it once a while, not on every call.
    fn check_guard(&self) -> Result<(), Error> {
        let r = self.guard.check(&self.login_key, &self.host_key, self.timing.hold);
        if let Err(e) = &r {
            debug!(camera = %self.endpoint.host, "not logging in: {e}");
        }
        r
    }

    async fn judge(&self, resp: Response, authed: bool, verify: bool) -> Result<Response, Error> {
        let s = resp.status();
        if s == StatusCode::FORBIDDEN && verify {
            return Err(self.refused(resp).await);
        }
        if s.is_success() {
            if authed {
                self.guard.accepted(&self.login_key, &self.host_key);
            }
            return Ok(resp);
        }
        Err(status_error(s))
    }

    /// One request, logging in as the camera asks (see the module's notes).
    pub async fn send(&self, method: Method, pq: &str, body: Option<Body>, opts: Opts) -> Result<Response, Error> {
        self.check_guard()?;
        let _turn = self.turn.acquire().await.map_err(|_| Error::Offline("closed".into()))?;
        let url = self.url(pq)?;
        let uri = wire_uri(&url);
        let (header, sent_nonce) = self.header(&method, &uri);
        let first = self
            .send_once(&method, url.clone(), header.as_deref(), body.as_ref(), opts.long)
            .await?;
        if first.status() != StatusCode::UNAUTHORIZED {
            return self.judge(first, header.is_some(), opts.verify).await;
        }
        let Some(fresh) = challenges(first.headers()) else {
            return Err(match header {
                // Our login, answered with no challenge at all: refused.
                Some(_) => self.refused(first).await,
                None => Error::Unanswerable(
                    first
                        .headers()
                        .get(WWW_AUTHENTICATE)
                        .and_then(|v| v.to_str().ok())
                        .and_then(|v| v.split_whitespace().next())
                        .unwrap_or("no challenge")
                        .to_string(),
                ),
            });
        };
        if header.is_some() {
            let refused = match &fresh {
                // The nonce we used, not stale: it's the password.
                Scheme::Digest(c) => sent_nonce.as_deref() == Some(c.nonce.as_str()) && !c.stale,
                Scheme::Basic => self.scheme_is_basic(),
            };
            if refused {
                return Err(self.refused(first).await);
            }
        }
        if let Scheme::Digest(c) = &fresh
            && !digest::signable(c)
        {
            return Err(Error::Unanswerable(c.algorithm.clone().unwrap_or_else(|| "qop".into())));
        }
        self.learn(fresh);
        let (header, _) = self.header(&method, &uri);
        let header = header.ok_or_else(|| Error::Unanswerable("digest".into()))?;
        let second = self.send_once(&method, url, Some(&header), body.as_ref(), opts.long).await?;
        if second.status() == StatusCode::UNAUTHORIZED {
            // A challenge this request just got: no second try.
            return Err(self.refused(second).await);
        }
        self.judge(second, true, opts.verify).await
    }

    /// An `Authorization` for `method pq` on a nonce nobody used yet, for a
    /// request that can't be sent twice (talk's endless upload): an
    /// unauthenticated read gets the camera's challenge first. `None` when
    /// the camera asks for no login.
    pub async fn fresh_authorization(&self, method: &Method, pq: &str) -> Result<(reqwest::Url, Option<String>), Error> {
        self.check_guard()?;
        let target = self.url(pq)?;
        let probe = self.url("/cgi-bin/magicBox.cgi?action=getDeviceType")?;
        let resp = {
            let _turn = self.turn.acquire().await.map_err(|_| Error::Offline("closed".into()))?;
            self.send_once(&Method::GET, probe, None, None, false).await?
        };
        if resp.status() == StatusCode::UNAUTHORIZED {
            match challenges(resp.headers()) {
                Some(s) => self.learn(s),
                None => return Err(Error::Unanswerable("no challenge".into())),
            }
        }
        let (header, _) = self.header(method, &wire_uri(&target));
        Ok((target, header))
    }

    /// What a request sent with [`Self::fresh_authorization`] was answered:
    /// a `401` there is a refusal (its nonce was fresh).
    pub async fn note_answer(&self, resp: Response) -> Result<Response, Error> {
        if resp.status() == StatusCode::UNAUTHORIZED {
            return Err(self.refused(resp).await);
        }
        self.judge(resp, true, false).await
    }

    /// The client for a request with no overall time limit (talk).
    pub fn long_http(&self) -> &reqwest::Client {
        &self.long
    }

    async fn text_of(resp: Response) -> Result<String, Error> {
        let bytes = resp.bytes().await.map_err(|_| Error::Offline("the answer was cut short".into()))?;
        if bytes.len() > 8 << 20 {
            return Err(Error::Bad("an answer over 8 MiB".into()));
        }
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    pub async fn get_text(&self, pq: &str, opts: Opts) -> Result<String, Error> {
        Self::text_of(self.send(Method::GET, pq, None, opts).await?).await
    }

    pub async fn get_table(&self, pq: &str) -> Result<Table, Error> {
        Ok(Table::parse(&self.get_text(pq, Opts::default()).await?))
    }

    pub async fn get_bytes(&self, pq: &str) -> Result<Bytes, Error> {
        let resp = self.send(Method::GET, pq, None, Opts::default()).await?;
        let bytes = resp.bytes().await.map_err(|_| Error::Offline("the answer was cut short".into()))?;
        if bytes.len() > 32 << 20 {
            return Err(Error::Bad("an answer over 32 MiB".into()));
        }
        Ok(bytes)
    }

    /// A write (`setConfig`, a PTZ command): `OK`, or the camera declined.
    pub async fn write(&self, pq: &str) -> Result<(), Error> {
        let text = self.get_text(pq, Opts::default()).await?;
        if kv::declined(&text) || !kv::ok(&text) {
            debug!(camera = %self.endpoint.host, answer = %text.lines().next().unwrap_or(""), "write declined");
            return Err(Error::Declined);
        }
        Ok(())
    }

    /// A JSON call (`/cgi-bin/api/…`).
    pub async fn post_json(&self, pq: &str, body: &serde_json::Value) -> Result<serde_json::Value, Error> {
        let body = Body {
            content_type: "application/json",
            bytes: body.to_string().into_bytes(),
        };
        let text = Self::text_of(self.send(Method::POST, pq, Some(body), Opts::default()).await?).await?;
        serde_json::from_str(&text).map_err(|_| Error::Bad("not JSON".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_keep_their_port() {
        let e = Endpoint::parse("192.168.1.20:8080");
        assert_eq!(e.base(), "http://192.168.1.20:8080");
        assert_eq!(e.port(), 8080);
        let p = Endpoint::parse(" 192.168.1.20 ");
        assert_eq!(p.base(), "http://192.168.1.20");
        assert_eq!(p.over_https().base(), "https://192.168.1.20");
        assert_eq!(Endpoint::parse("cam.local:443").base(), "https://cam.local:443");
    }

    #[test]
    fn a_login_is_remembered_without_its_password() {
        let e = Endpoint::parse("10.0.0.2");
        let k = login_key(&e, "admin", "secret-password");
        assert!(!k.contains("secret-password"), "{k}");
        assert_ne!(k, login_key(&e, "admin", "another"));
        assert!(says_locked("Error\r\nUser is locked"));
        assert!(!says_locked("Error"));
    }

    #[tokio::test(start_paused = true)]
    async fn a_refusal_is_held_then_tried_again() {
        let g = Guard::default();
        let hold = Duration::from_secs(1800);
        assert_eq!(g.check("l", "h", hold), Ok(()));
        g.refuse("l");
        assert!(matches!(g.check("l", "h", hold), Err(Error::Held { .. })));
        assert_eq!(g.check("other", "h", hold), Ok(()), "another password is tried");
        tokio::time::advance(hold).await;
        assert_eq!(g.check("l", "h", hold), Ok(()));
        g.lock("h");
        assert!(
            matches!(g.check("other", "h", hold), Err(Error::Locked { .. })),
            "a lock holds every login"
        );
        g.accepted("other", "h");
        assert_eq!(g.check("other", "h", hold), Ok(()));
    }
}
