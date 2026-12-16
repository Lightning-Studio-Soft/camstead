//! One device's ISAPI: requests logged in as it asks (`auth.rs`), over
//! HTTPS with its pinned certificate (`tls.rs`) or plain HTTP, and the
//! device's answers read the same way everywhere (`ResponseStatus`).
//!
//! **A refused login is tried once, and not again for half an hour.** The
//! device locks the hub's address out for 30 minutes after five wrong
//! passwords (RTSP and ONVIF too), so a refusal is remembered by the
//! factory's [`Guard`], by host, user and password (as the Dahua driver
//! does, ADR 0054): every later call with that login, from any camera of
//! the device and any driver the factory makes, fails at once without a
//! request for [`HOLD`]. A new password is tried. A reply saying the
//! address is locked holds every login there for as long as the device
//! said.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use bytes::Bytes;
use camstead_core::driver::DriverError;
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE, HeaderMap, WWW_AUTHENTICATE};
use reqwest::{Method, StatusCode};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::Instant;
use tracing::{debug, warn};

use crate::auth::{self, Scheme, UserCheck};
use crate::tls::{self, Pin};
use crate::xml;

/// How long a connection may take (a busy camera's TLS handshake included).
pub const CONNECT_WAIT: Duration = Duration::from_secs(6);
/// How long an ordinary call may take.
pub const CALL_WAIT: Duration = Duration::from_secs(12);
/// The longest reply head or body read by hand (`raw_put`).
const RAW_LIMIT: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Transport {
    Http,
    Https,
}

impl Transport {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Https => "https",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "http" => Some(Self::Http),
            "https" => Some(Self::Https),
            _ => None,
        }
    }
}

/// Where a device's ISAPI answers.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Endpoint {
    pub transport: Transport,
    pub host: String,
    pub port: u16,
}

impl Endpoint {
    pub fn new(transport: Transport, host: &str, port: u16) -> Self {
        Self {
            transport,
            host: host.to_string(),
            port,
        }
    }

    fn authority(&self) -> String {
        let host = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        let default = match self.transport {
            Transport::Http => 80,
            Transport::Https => 443,
        };
        if self.port == default {
            host
        } else {
            format!("{host}:{}", self.port)
        }
    }

    pub fn base(&self) -> String {
        format!("{}://{}", self.transport.as_str(), self.authority())
    }
}

/// An address as the owner typed it: a host, maybe with a port.
pub fn split_host(input: &str) -> (String, Option<u16>) {
    let input = input.trim();
    if let Some(rest) = input.strip_prefix('[') {
        // `[fe80::1]:8080`
        if let Some((host, after)) = rest.split_once(']') {
            return (host.to_string(), after.strip_prefix(':').and_then(|p| p.parse().ok()));
        }
    }
    match input.split_once(':') {
        // One colon: a host and its port. More: a bare IPv6 address.
        Some((host, port)) if !port.contains(':') => match port.parse() {
            Ok(p) => (host.to_string(), Some(p)),
            Err(_) => (input.to_string(), None),
        },
        _ => (input.to_string(), None),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("the camera refused the username or password")]
    Rejected { tries_left: Option<u32> },
    #[error("the camera locked out the hub's address after wrong passwords")]
    Locked(Option<u32>),
    #[error("the camera isn't activated yet")]
    NotActivated,
    #[error("{0}")]
    Offline(String),
    #[error("the camera's HTTPS certificate changed since it was added")]
    CertChanged,
    #[error("not supported: {0}")]
    NotSupported(String),
    /// The device's `ResponseStatus` said no (`statusCode`, `subStatusCode`).
    #[error("the camera refused it ({code}: {sub})")]
    Refused { code: i64, sub: String },
    #[error("the camera needs a restart for that")]
    RebootRequired,
    #[error("{0}")]
    Protocol(String),
}

impl From<Error> for DriverError {
    fn from(e: Error) -> Self {
        match e {
            Error::Rejected { .. } => DriverError::AuthFailed,
            Error::Locked(secs) => DriverError::LockedOut(secs),
            Error::NotActivated => DriverError::Unsupported(
                "this camera isn't activated yet: set its password with Hikvision's SADP tool or its web page first".into(),
            ),
            Error::Offline(m) => DriverError::Offline(m),
            Error::CertChanged => DriverError::Offline(
                "the camera's HTTPS certificate changed since it was added; if it was reset, remove it and add it again".into(),
            ),
            Error::NotSupported(m) => DriverError::Unsupported(m),
            Error::Refused { code: 5 | 6, sub } => DriverError::InvalidSetting(format!("the camera refused the value ({sub})")),
            Error::Refused { code: 4, sub } => DriverError::Unsupported(format!("the camera can't do that ({sub})")),
            e @ (Error::Refused { .. } | Error::RebootRequired | Error::Protocol(_)) => DriverError::Other(e.to_string()),
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// How long a refused login is answered by the hub itself (the device's
/// own lock lasts 30 minutes).
pub const HOLD: Duration = Duration::from_secs(30 * 60);

/// Logins a device refused, and addresses it locked, with until when.
/// Shared by every client the factory makes.
#[derive(Debug)]
pub struct Guard {
    refused: std::sync::Mutex<HashMap<String, Instant>>,
    locked: std::sync::Mutex<HashMap<String, Instant>>,
    hold: Duration,
}

impl Default for Guard {
    fn default() -> Self {
        Self::new(HOLD)
    }
}

impl Guard {
    /// `hold`: how long a refused login stays refused (tests shorten it).
    pub fn new(hold: Duration) -> Self {
        Self {
            refused: std::sync::Mutex::new(HashMap::new()),
            locked: std::sync::Mutex::new(HashMap::new()),
            hold,
        }
    }

    fn check(&self, login: &str, host: &str) -> Result<()> {
        let now = Instant::now();
        if let Some(until) = self.locked.lock().expect("poisoned").get(host).copied()
            && until > now
        {
            return Err(Error::Locked(Some((until - now).as_secs().max(1) as u32)));
        }
        if let Some(until) = self.refused.lock().expect("poisoned").get(login).copied()
            && until > now
        {
            return Err(Error::Rejected { tries_left: None });
        }
        Ok(())
    }

    fn refuse(&self, login: &str) {
        self.refused
            .lock()
            .expect("poisoned")
            .insert(login.to_string(), Instant::now() + self.hold);
    }

    fn lock(&self, host: &str, secs: Option<u32>) {
        let for_ = secs.map_or(HOLD, |s| Duration::from_secs(u64::from(s)));
        self.locked
            .lock()
            .expect("poisoned")
            .insert(host.to_string(), Instant::now() + for_);
    }

    fn accepted(&self, login: &str, host: &str) {
        self.refused.lock().expect("poisoned").remove(login);
        self.locked.lock().expect("poisoned").remove(host);
    }
}

/// Which login: host and port, user, and a hash of the password (never the
/// password itself).
fn login_key(endpoint: &Endpoint, user: &str, password: &str) -> String {
    use sha2::{Digest, Sha256};
    let hash = hex::encode(Sha256::digest(password.as_bytes()));
    format!("{}:{}|{user}|{}", endpoint.host, endpoint.port, &hash[..16])
}

/// Something to read and write a raw connection with (`raw_put`).
pub trait RawIo: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> RawIo for T {}

pub struct Isapi {
    endpoint: Endpoint,
    user: String,
    password: String,
    http: reqwest::Client,
    tls: Arc<rustls::ClientConfig>,
    pin: Arc<Pin>,
    guard: Arc<Guard>,
    login: String,
    warned_basic: AtomicBool,
}

impl std::fmt::Debug for Isapi {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Isapi")
            .field("endpoint", &self.endpoint)
            .field("user", &self.user)
            .finish_non_exhaustive()
    }
}

/// What an address answers without a login (`probe`, choosing HTTPS or
/// HTTP).
#[derive(Debug, Clone, Default)]
pub struct Anonymous {
    pub status: u16,
    pub server: Option<String>,
    pub challenges: Vec<String>,
    pub body: String,
}

impl Anonymous {
    /// It looks like Hikvision's firmware: its web server's name, its
    /// realm, or ISAPI's own XML.
    pub fn is_hikvision(&self) -> bool {
        const SERVERS: [&str; 4] = ["hikvision-webs", "dnvrs-webs", "dvrdvs-webs", "app-webs"];
        let server = self.server.as_deref().unwrap_or_default().to_ascii_lowercase();
        let realm_says = self.challenges.iter().any(|c| c.to_ascii_lowercase().contains("hikvision"));
        let body = &self.body;
        let xml_says = body.contains("<userCheck")
            || body.contains("isapi.org/ver")
            || body.contains("hikvision.com/ver")
            || (self.status == 200 && body.contains("<DeviceInfo"));
        SERVERS.iter().any(|s| server.starts_with(s)) || realm_says || xml_says
    }
}

impl Isapi {
    /// `pin`: the certificate learnt when the camera was added (`None`
    /// learns it); `guard`: the factory's refused logins.
    pub fn new(endpoint: Endpoint, user: &str, password: &str, pin: Option<String>, guard: Arc<Guard>) -> Result<Self> {
        let pin = Arc::new(Pin::new(pin));
        let tls = Arc::new(tls::client_config(Arc::clone(&pin)).map_err(Error::Protocol)?);
        let http = reqwest::Client::builder()
            .tls_backend_preconfigured((*tls).clone())
            .connect_timeout(CONNECT_WAIT)
            .pool_idle_timeout(Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| Error::Protocol(e.to_string()))?;
        Ok(Self {
            login: login_key(&endpoint, user, password),
            endpoint,
            user: user.to_string(),
            password: password.to_string(),
            http,
            tls,
            pin,
            guard,
            warned_basic: AtomicBool::new(false),
        })
    }

    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }

    pub fn username(&self) -> &str {
        &self.user
    }

    pub fn password(&self) -> &str {
        &self.password
    }

    /// The device's certificate (HTTPS): pinned, or learnt by now.
    pub fn certificate(&self) -> Option<String> {
        match self.endpoint.transport {
            Transport::Https => self.pin.current(),
            Transport::Http => None,
        }
    }

    /// What `endpoint` answers to an anonymous `GET /ISAPI/System/deviceInfo`
    /// (no login: never counts as a wrong password).
    pub async fn anonymous(endpoint: &Endpoint, wait: Duration) -> Result<Anonymous> {
        let probe = Self::new(endpoint.clone(), "", "", None, Arc::default())?;
        let url = format!("{}/ISAPI/System/deviceInfo", endpoint.base());
        let resp = probe
            .http
            .get(url)
            .timeout(wait)
            .send()
            .await
            .map_err(|e| Error::Offline(e.without_url().to_string()))?;
        let headers = resp.headers().clone();
        let status = resp.status().as_u16();
        let body = tokio::time::timeout(wait, resp.text())
            .await
            .ok()
            .and_then(|r| r.ok())
            .unwrap_or_default();
        Ok(Anonymous {
            status,
            server: headers.get("server").and_then(|v| v.to_str().ok()).map(str::to_string),
            challenges: challenges(&headers),
            body: body.chars().take(8192).collect(),
        })
    }

    /// Fails at once while this login is refused (or the address locked).
    fn check_refusal(&self) -> Result<()> {
        self.guard.check(&self.login, &self.endpoint.host)
    }

    fn refuse(&self, check: &UserCheck) -> Error {
        if check.locked {
            self.guard.lock(&self.endpoint.host, check.unlock_secs);
            warn!(
                host = %self.endpoint.host,
                minutes = check.unlock_secs.map(|s| s.div_ceil(60)),
                "the camera has locked out the hub's address after wrong passwords; no login until it lifts"
            );
            Error::Locked(check.unlock_secs)
        } else {
            self.guard.refuse(&self.login);
            warn!(
                host = %self.endpoint.host,
                tries_left = check.tries_left,
                minutes = self.guard.hold.as_secs().div_ceil(60),
                "the camera refused the login; not trying it again for a while"
            );
            Error::Rejected {
                tries_left: check.tries_left,
            }
        }
    }

    fn sent_error(&self, e: reqwest::Error) -> Error {
        if self.pin.refused() {
            return Error::CertChanged;
        }
        if e.is_timeout() {
            Error::Offline("the camera didn't answer in time".into())
        } else if e.is_connect() {
            Error::Offline("the camera doesn't answer".into())
        } else {
            Error::Offline(format!("the camera's connection failed ({})", e.without_url()))
        }
    }

    /// A request logged in as the device asks: anonymous first, then with
    /// the answer to its challenge. A refusal of that answer is held by the
    /// guard.
    pub async fn request(&self, method: Method, path: &str, body: Option<Bytes>, wait: Option<Duration>) -> Result<reqwest::Response> {
        self.check_refusal()?;
        let url = format!("{}{path}", self.endpoint.base());
        let build = |auth: Option<String>| {
            let mut rb = self.http.request(method.clone(), &url);
            if let Some(w) = wait {
                rb = rb.timeout(w);
            }
            if let Some(b) = &body {
                rb = rb.header(CONTENT_TYPE, "application/xml; charset=\"UTF-8\"").body(b.clone());
            }
            if let Some(a) = auth {
                rb = rb.header(AUTHORIZATION, a);
            }
            rb
        };
        let first = build(None).send().await.map_err(|e| self.sent_error(e))?;
        if first.status() != StatusCode::UNAUTHORIZED {
            return Ok(first);
        }
        let (scheme, check) = read_challenge(first).await;
        if check.not_activated {
            return Err(Error::NotActivated);
        }
        if check.locked {
            // Locked before this login was even sent: don't send it.
            return Err(self.refuse(&check));
        }
        let scheme = scheme.ok_or_else(|| Error::Protocol("the camera asks for a login the hub can't give".into()))?;
        self.warn_basic(&scheme);
        let mut answer = build(Some(self.authorization(&scheme, method.as_str(), path)))
            .send()
            .await
            .map_err(|e| self.sent_error(e))?;
        if answer.status() != StatusCode::UNAUTHORIZED {
            self.guard.accepted(&self.login, &self.endpoint.host);
            return Ok(answer);
        }
        let (again, mut check) = read_challenge(answer).await;
        // A nonce that ran out isn't a wrong password: once more with the
        // new one.
        if let Some(Scheme::Digest(c)) = &again
            && c.stale
        {
            debug!(host = %self.endpoint.host, "camera nonce expired; answering its new one");
            answer = build(Some(self.authorization(again.as_ref().expect("checked"), method.as_str(), path)))
                .send()
                .await
                .map_err(|e| self.sent_error(e))?;
            if answer.status() != StatusCode::UNAUTHORIZED {
                self.guard.accepted(&self.login, &self.endpoint.host);
                return Ok(answer);
            }
            check = read_challenge(answer).await.1;
        }
        if check.not_activated {
            return Err(Error::NotActivated);
        }
        Err(self.refuse(&check))
    }

    fn authorization(&self, scheme: &Scheme, method: &str, path: &str) -> String {
        auth::authorization(scheme, &self.user, &self.password, method, path, &auth::cnonce())
    }

    fn warn_basic(&self, scheme: &Scheme) {
        if *scheme == Scheme::Basic && self.endpoint.transport == Transport::Http && !self.warned_basic.swap(true, Ordering::Relaxed) {
            warn!(
                host = %self.endpoint.host,
                "the camera offers only Basic login over plain HTTP: its password crosses the network readable; turn on Digest or HTTPS on the camera"
            );
        }
    }

    /// The body of a `GET` (a 2xx), as text.
    pub async fn get(&self, path: &str) -> Result<String> {
        let resp = self.request(Method::GET, path, None, Some(CALL_WAIT)).await?;
        let resp = checked(resp, path).await?;
        resp.text()
            .await
            .map_err(|e| Error::Offline(format!("reply cut short ({})", e.without_url())))
    }

    /// The body of a `GET`, as bytes (a picture).
    pub async fn get_bytes(&self, path: &str) -> Result<Bytes> {
        let resp = self.request(Method::GET, path, None, Some(CALL_WAIT)).await?;
        let resp = checked(resp, path).await?;
        resp.bytes()
            .await
            .map_err(|e| Error::Offline(format!("reply cut short ({})", e.without_url())))
    }

    /// `PUT`s `xml` (or nothing) and checks the device's `ResponseStatus`.
    pub async fn put(&self, path: &str, xml: Option<String>) -> Result<String> {
        self.send_checked(Method::PUT, path, xml).await
    }

    pub async fn post(&self, path: &str, xml: Option<String>) -> Result<String> {
        self.send_checked(Method::POST, path, xml).await
    }

    pub async fn delete(&self, path: &str) -> Result<String> {
        self.send_checked(Method::DELETE, path, None).await
    }

    async fn send_checked(&self, method: Method, path: &str, xml: Option<String>) -> Result<String> {
        let resp = self.request(method, path, xml.map(Bytes::from), Some(CALL_WAIT)).await?;
        let resp = checked(resp, path).await?;
        let text = resp.text().await.unwrap_or_default();
        response_status(&text)?;
        Ok(text)
    }

    /// A long `GET` (the alert stream): the reply as it comes, no time
    /// limit past the connection.
    pub async fn stream(&self, path: &str) -> Result<reqwest::Response> {
        let resp = self.request(Method::GET, path, None, None).await?;
        checked(resp, path).await
    }

    async fn connect_raw(&self) -> Result<Box<dyn RawIo>> {
        let addr = (self.endpoint.host.as_str(), self.endpoint.port);
        let tcp = tokio::time::timeout(CONNECT_WAIT, TcpStream::connect(addr))
            .await
            .map_err(|_| Error::Offline("the camera didn't answer in time".into()))?
            .map_err(|_| Error::Offline("the camera doesn't answer".into()))?;
        let _ = tcp.set_nodelay(true);
        match self.endpoint.transport {
            Transport::Http => Ok(Box::new(tcp)),
            Transport::Https => {
                let name = rustls::pki_types::ServerName::try_from(self.endpoint.host.clone())
                    .map_err(|_| Error::Protocol("not a host name".into()))?;
                let connector = tokio_rustls::TlsConnector::from(Arc::clone(&self.tls));
                let tls = tokio::time::timeout(CONNECT_WAIT, connector.connect(name, tcp))
                    .await
                    .map_err(|_| Error::Offline("the camera's TLS didn't answer in time".into()))?
                    .map_err(|_| {
                        if self.pin.refused() {
                            Error::CertChanged
                        } else {
                            Error::Offline("the camera's TLS failed".into())
                        }
                    })?;
                Ok(Box::new(tls))
            }
        }
    }

    /// `PUT path` with `Content-Length: 0`, logged in, on a connection of
    /// its own, which is handed back once the device said 200: Hikvision's
    /// two-way audio then reads raw audio from it (go2rtc's `isapi` client
    /// and Scrypted do the same).
    pub async fn raw_put(&self, path: &str) -> Result<Box<dyn RawIo>> {
        self.check_refusal()?;
        let head = |auth: Option<String>| {
            let mut h = format!(
                "PUT {path} HTTP/1.1\r\nHost: {}\r\nContent-Type: application/octet-stream\r\nContent-Length: 0\r\nConnection: keep-alive\r\n",
                self.endpoint.authority()
            );
            if let Some(a) = auth {
                h.push_str(&format!("Authorization: {a}\r\n"));
            }
            h.push_str("\r\n");
            h
        };
        let mut io = self.connect_raw().await?;
        let first = raw_exchange(&mut io, &head(None)).await?;
        if first.status == 200 {
            return Ok(io);
        }
        if first.status != 401 {
            return Err(raw_status(first.status, path));
        }
        let check = auth::user_check(&first.body);
        if check.not_activated {
            return Err(Error::NotActivated);
        }
        if check.locked {
            return Err(self.refuse(&check));
        }
        let scheme = auth::choose(first.challenges.iter().map(String::as_str))
            .ok_or_else(|| Error::Protocol("the camera asks for a login the hub can't give".into()))?;
        self.warn_basic(&scheme);
        if !first.reusable {
            io = self.connect_raw().await?;
        }
        let answer = raw_exchange(&mut io, &head(Some(self.authorization(&scheme, "PUT", path)))).await?;
        match answer.status {
            200 => {
                self.guard.accepted(&self.login, &self.endpoint.host);
                Ok(io)
            }
            401 => Err(self.refuse(&auth::user_check(&answer.body))),
            s => Err(raw_status(s, path)),
        }
    }
}

fn challenges(headers: &HeaderMap) -> Vec<String> {
    headers
        .get_all(WWW_AUTHENTICATE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .map(str::to_string)
        .collect()
}

async fn read_challenge(resp: reqwest::Response) -> (Option<Scheme>, UserCheck) {
    let headers = challenges(resp.headers());
    let body = tokio::time::timeout(CALL_WAIT, resp.text())
        .await
        .ok()
        .and_then(|r| r.ok())
        .unwrap_or_default();
    (auth::choose(headers.iter().map(String::as_str)), auth::user_check(&body))
}

/// A 2xx goes on; anything else becomes the error it means.
async fn checked(resp: reqwest::Response, path: &str) -> Result<reqwest::Response> {
    let status = resp.status();
    if status.is_success() {
        return Ok(resp);
    }
    let text = tokio::time::timeout(CALL_WAIT, resp.text())
        .await
        .ok()
        .and_then(|r| r.ok())
        .unwrap_or_default();
    // A `ResponseStatus` says why better than the HTTP status.
    if let Err(e) = response_status(&text)
        && !matches!(e, Error::Protocol(_))
    {
        return Err(e);
    }
    Err(match status.as_u16() {
        404 | 405 | 501 => Error::NotSupported(format!("{} ({status})", short(path))),
        403 => Error::NotSupported(format!("{} is forbidden for this user ({status})", short(path))),
        503 => Error::Offline("the camera is busy".into()),
        _ => Error::Protocol(format!("{} answered {status}", short(path))),
    })
}

/// A path without its query (logs and errors).
fn short(path: &str) -> &str {
    path.split('?').next().unwrap_or(path)
}

/// The device's `ResponseStatus`: `Ok` for `statusCode` 1 (or a body that
/// isn't one: most reads answer with their own document).
pub fn response_status(text: &str) -> Result<()> {
    if !text.contains("ResponseStatus") {
        return Ok(());
    }
    let Ok(doc) = xml::parse(text.trim()) else {
        return Ok(());
    };
    let root = doc.root_element();
    if root.tag_name().name() != "ResponseStatus" {
        return Ok(());
    }
    let code: i64 = xml::child_text(root, "statusCode").and_then(|c| c.parse().ok()).unwrap_or(1);
    let sub = xml::child_text(root, "subStatusCode").unwrap_or("").to_string();
    match code {
        0 | 1 => Ok(()),
        2 => Err(Error::Offline("the camera is busy".into())),
        7 => Err(Error::RebootRequired),
        4 if sub.eq_ignore_ascii_case("notSupport") => Err(Error::NotSupported(sub)),
        code => Err(Error::Refused { code, sub }),
    }
}

fn raw_status(status: u16, path: &str) -> Error {
    match status {
        404 | 405 | 501 | 403 => Error::NotSupported(format!("{} ({status})", short(path))),
        _ => Error::Protocol(format!("{} answered {status}", short(path))),
    }
}

/// A reply read by hand.
#[derive(Debug, Default)]
struct RawReply {
    status: u16,
    challenges: Vec<String>,
    body: String,
    /// The connection can carry the next request.
    reusable: bool,
}

async fn raw_exchange(io: &mut Box<dyn RawIo>, head: &str) -> Result<RawReply> {
    tokio::time::timeout(CALL_WAIT, async {
        io.write_all(head.as_bytes())
            .await
            .map_err(|_| Error::Offline("the camera closed the connection".into()))?;
        io.flush()
            .await
            .map_err(|_| Error::Offline("the camera closed the connection".into()))?;
        let mut buf = Vec::new();
        let mut chunk = [0u8; 2048];
        let end = loop {
            if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break i + 4;
            }
            if buf.len() > RAW_LIMIT {
                return Err(Error::Protocol("reply head too long".into()));
            }
            // One byte past the head stays unread: on a 200 it's audio.
            let n = io
                .read(&mut chunk[..1])
                .await
                .map_err(|_| Error::Offline("the camera closed the connection".into()))?;
            if n == 0 {
                return Err(Error::Offline("the camera closed the connection".into()));
            }
            buf.extend_from_slice(&chunk[..n]);
        };
        let head = String::from_utf8_lossy(&buf[..end]).to_string();
        let mut lines = head.split("\r\n");
        let status = lines
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| Error::Protocol("not an HTTP reply".into()))?;
        let mut reply = RawReply {
            status,
            reusable: true,
            ..RawReply::default()
        };
        let mut length = None;
        for line in lines {
            let Some((name, value)) = line.split_once(':') else { continue };
            let (name, value) = (name.trim().to_ascii_lowercase(), value.trim());
            match name.as_str() {
                "www-authenticate" => reply.challenges.push(value.to_string()),
                "content-length" => length = value.parse::<usize>().ok(),
                "connection" if value.eq_ignore_ascii_case("close") => reply.reusable = false,
                "transfer-encoding" => reply.reusable = false,
                _ => {}
            }
        }
        // A refusal's body says why; a 200's is the audio channel.
        if status != 200 {
            match length {
                Some(n) if n <= RAW_LIMIT => {
                    let mut body = vec![0u8; n];
                    io.read_exact(&mut body)
                        .await
                        .map_err(|_| Error::Offline("the camera closed the connection".into()))?;
                    reply.body = String::from_utf8_lossy(&body).to_string();
                }
                _ => reply.reusable = false,
            }
        }
        Ok(reply)
    })
    .await
    .map_err(|_| Error::Offline("the camera didn't answer in time".into()))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_with_and_without_ports() {
        assert_eq!(split_host("192.168.1.64"), ("192.168.1.64".into(), None));
        assert_eq!(split_host(" 192.168.1.64:8080 "), ("192.168.1.64".into(), Some(8080)));
        assert_eq!(split_host("[fe80::1]:443"), ("fe80::1".into(), Some(443)));
        assert_eq!(split_host("fe80::1"), ("fe80::1".into(), None));
        assert_eq!(split_host("cam.local:x"), ("cam.local:x".into(), None));
        assert_eq!(Endpoint::new(Transport::Https, "10.0.0.2", 443).base(), "https://10.0.0.2");
        assert_eq!(Endpoint::new(Transport::Http, "10.0.0.2", 8080).base(), "http://10.0.0.2:8080");
        assert_eq!(Endpoint::new(Transport::Http, "fe80::1", 80).base(), "http://[fe80::1]");
    }

    #[test]
    fn response_status_reads_the_devices_answer() {
        let ok = r#"<?xml version="1.0" encoding="UTF-8"?><ResponseStatus version="2.0" xmlns="http://www.isapi.org/ver20/XMLSchema"><requestURL>/ISAPI/PTZCtrl/channels/1/presets/2/goto</requestURL><statusCode>1</statusCode><statusString>OK</statusString><subStatusCode>ok</subStatusCode></ResponseStatus>"#;
        assert_eq!(response_status(ok), Ok(()));
        assert_eq!(
            response_status(&ok.replace(">1<", ">6<").replace(">ok<", ">badParameters<")),
            Err(Error::Refused {
                code: 6,
                sub: "badParameters".into()
            })
        );
        assert_eq!(response_status(&ok.replace(">1<", ">7<")), Err(Error::RebootRequired));
        assert!(matches!(
            response_status(&ok.replace(">1<", ">4<").replace(">ok<", ">notSupport<")),
            Err(Error::NotSupported(_))
        ));
        assert_eq!(response_status("<DeviceInfo/>"), Ok(()));
        let e: DriverError = Error::Refused {
            code: 6,
            sub: "badParameters".into(),
        }
        .into();
        assert!(matches!(e, DriverError::InvalidSetting(_)));
        assert_eq!(DriverError::from(Error::Locked(Some(60))), DriverError::LockedOut(Some(60)));
        assert_eq!(DriverError::from(Error::Rejected { tries_left: Some(3) }), DriverError::AuthFailed);
    }

    #[tokio::test(start_paused = true)]
    async fn the_guard_holds_a_refused_login_and_a_locked_address() {
        let g = Guard::new(Duration::from_secs(60));
        let cam = Endpoint::new(Transport::Https, "192.0.2.64", 443);
        let wrong = login_key(&cam, "admin", "wrong");
        let right = login_key(&cam, "admin", "right");
        assert!(!wrong.contains("wrong"), "never the password itself");
        g.refuse(&wrong);
        assert_eq!(g.check(&wrong, "192.0.2.64"), Err(Error::Rejected { tries_left: None }));
        assert_eq!(g.check(&right, "192.0.2.64"), Ok(()), "another password is tried");
        tokio::time::advance(Duration::from_secs(61)).await;
        assert_eq!(g.check(&wrong, "192.0.2.64"), Ok(()), "once the hold is over");
        // A lock holds every login to the address, as long as it said.
        g.lock("192.0.2.64", Some(120));
        assert_eq!(g.check(&right, "192.0.2.64"), Err(Error::Locked(Some(120))));
        assert_eq!(g.check(&right, "192.0.2.65"), Ok(()));
        tokio::time::advance(Duration::from_secs(100)).await;
        assert_eq!(g.check(&right, "192.0.2.64"), Err(Error::Locked(Some(20))));
        // A login that works clears both.
        g.refuse(&wrong);
        g.accepted(&wrong, "192.0.2.64");
        assert_eq!(g.check(&wrong, "192.0.2.64"), Ok(()));
    }

    #[test]
    fn recognises_hikvision_firmware_without_a_login() {
        let mut a = Anonymous {
            status: 401,
            server: Some("App-webs/".into()),
            ..Anonymous::default()
        };
        assert!(a.is_hikvision());
        a.server = Some("lighttpd".into());
        assert!(!a.is_hikvision());
        a.challenges = vec![r#"Digest realm="Hikvision", nonce="n""#.into()];
        assert!(a.is_hikvision());
        a.challenges.clear();
        a.body = r#"<userCheck><statusValue>401</statusValue></userCheck>"#.into();
        assert!(a.is_hikvision());
        // Another brand's login page isn't.
        let other = Anonymous {
            status: 401,
            server: Some("Webs".into()),
            challenges: vec![r#"Digest realm="Login to 4J0E", nonce="n""#.into()],
            body: "<html>401</html>".into(),
        };
        assert!(!other.is_hikvision());
    }
}
