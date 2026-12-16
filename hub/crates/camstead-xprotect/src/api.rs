//! One XProtect API Gateway (`/API/rest/v1`, Milestone's MIP VMS API): its
//! identity provider's token for a basic user (`grant_type=password`
//! through the gateway) or a Windows user (`windows_credentials` with
//! NTLM, asked of the identity provider itself: the gateway doesn't pass
//! NTLM through), the configuration API's cameras, streams and hardware,
//! live JPEGs, event types, and the WebRTC signalling API's calls.
//!
//! **A refused login is sent once**, then held 30 minutes for that server
//! and user (`camstead_bridge::Guard`): XProtect locks a basic user out
//! after failed logins, and a Windows user's domain counts them. The probe
//! reads the identity provider's OpenID configuration, which needs no
//! login.
//!
//! Facts from Milestone's MIP VMS API reference and its OpenAPI documents
//! (MIT), and the protocol samples (MIT): see NOTICE.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use bytes::Bytes;
use camstead_bridge::{Endpoint, Guard, Pin, Trust, login_key};
use camstead_core::driver::DriverError;
use reqwest::StatusCode;
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE, WWW_AUTHENTICATE};
use serde_json::{Value, json};
use tokio::time::Instant;
use tracing::{debug, info};

use crate::ntlm;

/// The identity provider's client for a token by password (Milestone's
/// samples and docs).
pub const CLIENT_ID: &str = "GrantValidatorClient";

/// How long things take; tests shorten them.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    pub request: Duration,
    pub hold: Duration,
    /// A token is renewed this long before it runs out.
    pub renew_before: Duration,
    /// How long the camera list answers for.
    pub cameras_fresh: Duration,
    /// How often the server's ICE candidates are asked for while a session
    /// starts, and for how long.
    pub candidates_every: Duration,
    pub candidates_for: Duration,
    pub pulse: Duration,
    pub event_ttl: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            request: Duration::from_secs(10),
            hold: camstead_bridge::guard::HOLD,
            renew_before: Duration::from_secs(60),
            cameras_fresh: Duration::from_secs(30),
            candidates_every: Duration::from_millis(250),
            candidates_for: Duration::from_secs(10),
            pulse: Duration::from_secs(5),
            event_ttl: Duration::from_secs(10 * 60),
        }
    }
}

#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    #[error("XProtect refused the login")]
    Refused,
    #[error("XProtect refused this login; {0}")]
    Held(String),
    #[error("the XProtect user may not do that")]
    Forbidden,
    #[error("XProtect's certificate changed since its cameras were added; add them again")]
    CertChanged,
    #[error("nothing answers at that address")]
    Unreachable,
    #[error("XProtect unreachable: {0}")]
    Offline(String),
    #[error("XProtect doesn't have that ({0})")]
    NotFound(String),
    #[error("XProtect answered {0}")]
    Status(u16),
    #[error("XProtect can't: {0}")]
    Unsupported(String),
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
            e @ (Error::Forbidden | Error::Unsupported(_)) => DriverError::Unsupported(e.to_string()),
            e @ (Error::CertChanged | Error::Unreachable | Error::Offline(_) | Error::NotFound(_) | Error::Status(_)) => {
                DriverError::Offline(e.to_string())
            }
            e @ Error::Bad(_) => DriverError::Other(e.to_string()),
        }
    }
}

impl From<Error> for camstead_cloudkeys::FeedError {
    fn from(e: Error) -> Self {
        use camstead_cloudkeys::FeedError;
        match e {
            Error::Refused | Error::Held(_) => FeedError::Refused,
            e @ (Error::Forbidden | Error::Unsupported(_)) => FeedError::Unsupported(e.to_string()),
            e => FeedError::Camera(e.to_string()),
        }
    }
}

/// Whose login it is: an XProtect basic user, or a Windows user
/// (`DOMAIN\name`, `.\name` for the server's own accounts).
#[derive(Clone, PartialEq, Eq)]
pub enum User {
    Basic(String),
    Windows { domain: String, name: String },
}

impl std::fmt::Debug for User {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Basic(_) => "Basic",
            Self::Windows { .. } => "Windows",
        })
    }
}

impl User {
    /// A name with a backslash is a Windows user's.
    pub fn of(login: &str) -> Self {
        let login = login.trim();
        if login.contains('\\') {
            let (domain, name) = ntlm::split_user(login);
            Self::Windows { domain, name }
        } else {
            Self::Basic(login.to_string())
        }
    }

    pub fn is_windows(&self) -> bool {
        matches!(self, Self::Windows { .. })
    }
}

/// One of the system's cameras.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Camera {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    /// Its hardware (the device it's a channel of).
    pub hardware: Option<String>,
}

pub fn camera_of(v: &Value) -> Option<Camera> {
    let id = v["id"].as_str().filter(|s| !s.is_empty())?.to_ascii_lowercase();
    let name = v["displayName"]
        .as_str()
        .or(v["name"].as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("Camera")
        .to_string();
    let parent = &v["relations"]["parent"];
    Some(Camera {
        id,
        name,
        enabled: v["enabled"].as_bool().unwrap_or(true),
        hardware: (parent["type"] == "hardware")
            .then(|| parent["id"].as_str().map(str::to_ascii_lowercase))
            .flatten(),
    })
}

/// One of a camera's streams.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamRef {
    /// `streamReferenceId`: what a WebRTC session's `streamId` names.
    pub id: String,
    pub name: String,
    pub live_default: bool,
}

/// A camera's streams from `/cameras/{id}/streams`: each item's `stream`
/// entries (the reference documents one item holding them all).
pub fn streams_of(v: &Value) -> Vec<StreamRef> {
    let mut out = Vec::new();
    for item in v["array"].as_array().into_iter().flatten() {
        for s in item["stream"].as_array().into_iter().flatten() {
            let Some(id) = s["streamReferenceId"].as_str().filter(|s| !s.is_empty()) else {
                continue;
            };
            if out.iter().any(|r: &StreamRef| r.id.eq_ignore_ascii_case(id)) {
                continue;
            }
            out.push(StreamRef {
                id: id.to_ascii_lowercase(),
                name: s["name"].as_str().or(s["displayName"].as_str()).unwrap_or("").to_string(),
                live_default: s["liveDefault"].as_bool().unwrap_or(false),
            });
        }
    }
    out
}

/// Which streams the hub's main and sub are: main the default live
/// stream (else the first), sub another one when there is one.
pub fn main_and_sub(streams: &[StreamRef]) -> (Option<String>, Option<String>) {
    let main = streams.iter().find(|s| s.live_default).or(streams.first());
    let sub = streams.iter().find(|s| Some(*s) != main);
    (main.map(|s| s.id.clone()), sub.map(|s| s.id.clone()))
}

/// How the server's WebRTC sessions name the camera: `deviceId` (2025 R2
/// and later: with its related microphone's sound) or `cameraId` (older,
/// video only).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionForm {
    Device,
    Camera,
}

impl SessionForm {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Device => "device",
            Self::Camera => "camera",
        }
    }

    pub fn parse(s: Option<&str>) -> Option<Self> {
        match s {
            Some("device") => Some(Self::Device),
            Some("camera") => Some(Self::Camera),
            _ => None,
        }
    }
}

/// A started WebRTC session: its id and the server's offer.
#[derive(Debug, Clone)]
pub struct Session {
    pub id: String,
    pub offer: String,
}

/// An SDP as the API carries it: a JSON `RTCSessionDescription` in a
/// string (Milestone's samples), or the SDP itself.
pub fn sdp_of(text: &str) -> Option<String> {
    let t = text.trim();
    if t.starts_with('{') {
        let v: Value = serde_json::from_str(t).ok()?;
        return v["sdp"].as_str().map(str::to_string);
    }
    t.starts_with("v=").then(|| t.to_string())
}

/// A candidate as the API carries it: a JSON `RTCIceCandidate` in a
/// string, or the candidate line itself.
pub fn candidate_of(text: &str) -> Option<String> {
    let t = text.trim();
    let line = if t.starts_with('{') {
        let v: Value = serde_json::from_str(t).ok()?;
        v["candidate"].as_str()?.to_string()
    } else {
        t.to_string()
    };
    let line = line.trim().trim_start_matches("a=").to_string();
    (!line.is_empty()).then_some(line)
}

/// The hub's candidate as the API takes it (`RTCIceCandidate`'s JSON).
pub fn candidate_json(line: &str, mid: &str) -> String {
    let line = line.trim().trim_start_matches("a=");
    json!({ "candidate": line, "sdpMid": mid, "sdpMLineIndex": 0, "usernameFragment": Value::Null }).to_string()
}

struct Token {
    value: String,
    until: Instant,
}

/// One XProtect, shared by its cameras.
pub struct Server {
    endpoint: Endpoint,
    user: User,
    password: String,
    key: String,
    trust: Trust,
    tls: Arc<rustls::ClientConfig>,
    http: reqwest::Client,
    guard: Arc<Guard>,
    timing: Timing,
    token: tokio::sync::Mutex<Option<Token>>,
    cameras: tokio::sync::Mutex<Option<(Instant, Vec<Camera>)>>,
    event_types: tokio::sync::Mutex<Option<HashMap<String, String>>>,
    form: Mutex<Option<SessionForm>>,
}

impl std::fmt::Debug for Server {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Server")
            .field("base", &self.endpoint.base())
            .field("user", &self.user)
            .finish_non_exhaustive()
    }
}

fn form_body(pairs: &[(&str, &str)]) -> String {
    let mut s = url::form_urlencoded::Serializer::new(String::new());
    for (k, v) in pairs {
        s.append_pair(k, v);
    }
    s.finish()
}

/// A token answer's `access_token` and its lifetime.
fn token_of(body: &[u8]) -> Result<(String, Duration), Error> {
    let v: Value = serde_json::from_slice(body).map_err(|_| Error::Bad("the token answer isn't JSON".into()))?;
    let token = v["access_token"]
        .as_str()
        .filter(|t| !t.is_empty())
        .ok_or_else(|| Error::Bad("no access token".into()))?;
    let secs = v["expires_in"].as_u64().unwrap_or(3600).clamp(10, 24 * 3600);
    Ok((token.to_string(), Duration::from_secs(secs)))
}

impl Server {
    pub fn new(endpoint: Endpoint, login: &str, password: &str, trust: Trust, guard: Arc<Guard>, timing: Timing) -> Result<Self, Error> {
        // One idle connection and HTTP/1.1: NTLM authenticates a
        // connection, so its two requests must go on the same one.
        let tls = Arc::new(trust.client_config().map_err(Error::Bad)?);
        let http = reqwest::Client::builder()
            .tls_backend_preconfigured(trust.client_config().map_err(Error::Bad)?)
            .connect_timeout(Duration::from_secs(5))
            .timeout(timing.request)
            .redirect(reqwest::redirect::Policy::none())
            .pool_max_idle_per_host(1)
            .http1_only()
            .build()
            .map_err(|e| Error::Bad(format!("http client: {e}")))?;
        Ok(Self {
            key: login_key(&format!("{}://{}", endpoint.scheme.as_str(), endpoint.keep()), login, password),
            endpoint,
            user: User::of(login),
            password: password.to_string(),
            trust,
            tls,
            http,
            guard,
            timing,
            token: tokio::sync::Mutex::new(None),
            cameras: tokio::sync::Mutex::new(None),
            event_types: tokio::sync::Mutex::new(None),
            form: Mutex::new(None),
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

    /// TLS with this server's trust (the events' WebSocket).
    pub fn tls(&self) -> Arc<rustls::ClientConfig> {
        Arc::clone(&self.tls)
    }

    pub fn user(&self) -> &User {
        &self.user
    }

    /// The session form learnt from the server (or the camera's saved one).
    pub fn form(&self) -> Option<SessionForm> {
        *self.form.lock().expect("poisoned")
    }

    pub fn set_form(&self, form: Option<SessionForm>) {
        let mut f = self.form.lock().expect("poisoned");
        if f.is_none() {
            *f = form;
        }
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

    /// A valid access token: the one held, else a new one (the login's one
    /// try; a refusal is held).
    pub async fn token(&self) -> Result<String, Error> {
        let mut held = self.token.lock().await;
        if let Some(t) = held.as_ref()
            && Instant::now() + self.timing.renew_before < t.until
        {
            return Ok(t.value.clone());
        }
        *held = None;
        self.guard.check(&self.key).map_err(|h| Error::Held(h.to_string()))?;
        let (value, lasts) = match &self.user {
            User::Basic(name) => self.basic_token(name).await,
            User::Windows { domain, name } => self.windows_token(domain, name).await,
        }
        .inspect_err(|e| {
            if *e == Error::Refused {
                info!(xprotect = %self.endpoint.base(), user = ?self.user, "XProtect refused the login; not sending it again for 30 minutes");
                self.guard.refuse(&self.key);
            }
        })?;
        self.guard.accepted(&self.key);
        debug!(xprotect = %self.endpoint.base(), user = ?self.user, secs = lasts.as_secs(), "XProtect: a token");
        *held = Some(Token {
            value: value.clone(),
            until: Instant::now() + lasts,
        });
        Ok(value)
    }

    /// When the token held now runs out (sessions renew theirs before).
    pub async fn token_until(&self) -> Option<Instant> {
        self.token.lock().await.as_ref().map(|t| t.until)
    }

    async fn forget_token(&self, refused: &str) {
        let mut held = self.token.lock().await;
        if held.as_ref().is_some_and(|t| t.value == refused) {
            *held = None;
        }
    }

    async fn basic_token(&self, name: &str) -> Result<(String, Duration), Error> {
        let body = form_body(&[
            ("grant_type", "password"),
            ("username", name),
            ("password", &self.password),
            ("client_id", CLIENT_ID),
        ]);
        let resp = self
            .http
            .post(format!("{}/API/IDP/connect/token", self.endpoint.base()))
            .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(body)
            .send()
            .await
            .map_err(|e| self.transport(&e))?;
        let status = resp.status();
        let bytes = resp.bytes().await.map_err(|e| self.transport(&e))?;
        match status {
            s if s.is_success() => token_of(&bytes),
            StatusCode::BAD_REQUEST | StatusCode::UNAUTHORIZED => {
                let v: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
                match v["error"].as_str() {
                    Some("invalid_grant" | "invalid_client" | "unauthorized_client") => Err(Error::Refused),
                    _ if status == StatusCode::UNAUTHORIZED => Err(Error::Refused),
                    Some(other) => Err(Error::Bad(format!("the identity provider said {other}"))),
                    None => Err(Error::Status(status.as_u16())),
                }
            }
            StatusCode::NOT_FOUND => Err(Error::NotFound("the identity provider".into())),
            s => Err(Error::Status(s.as_u16())),
        }
    }

    /// NTLM to the identity provider: NEGOTIATE, its CHALLENGE, then the
    /// AUTHENTICATE with the NTLMv2 response, on one connection.
    async fn windows_token(&self, domain: &str, name: &str) -> Result<(String, Duration), Error> {
        let url = format!("{}/IDP/connect/token", self.endpoint.base());
        let body = form_body(&[("grant_type", "windows_credentials"), ("client_id", CLIENT_ID)]);
        let b64 = base64::engine::general_purpose::STANDARD;
        let neg = ntlm::negotiate();
        let resp = self
            .http
            .post(&url)
            .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(AUTHORIZATION, format!("NTLM {}", b64.encode(&neg)))
            .body(body.clone())
            .send()
            .await
            .map_err(|e| self.transport(&e))?;
        let status = resp.status();
        let challenge_msg = resp
            .headers()
            .get_all(WWW_AUTHENTICATE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .find_map(|v| v.strip_prefix("NTLM "))
            .and_then(|c| b64.decode(c.trim()).ok());
        // Read it all, so the connection is free for the next request.
        let _ = resp.bytes().await;
        if status == StatusCode::NOT_FOUND {
            return Err(Error::NotFound("the identity provider".into()));
        }
        let Some(challenge_msg) = challenge_msg else {
            return Err(Error::Unsupported(format!(
                "Windows users: the identity provider answered {} with no NTLM challenge",
                status.as_u16()
            )));
        };
        let challenge = ntlm::Challenge::parse(&challenge_msg).ok_or_else(|| Error::Bad("the NTLM challenge didn't read".into()))?;
        let cert = match self.trust.pin() {
            Pin::Cert(hex) if self.endpoint.tls() => hex::decode(hex).ok(),
            _ => None,
        };
        let target = format!("HTTP/{}", self.endpoint.host);
        let login = ntlm::Login {
            user: name,
            domain,
            password: &self.password,
            workstation: "CAMSTEAD",
            target: &target,
            cert_hash: cert.as_deref(),
        };
        let auth = ntlm::authenticate(
            &login,
            &neg,
            &challenge_msg,
            &challenge,
            rand::random(),
            ntlm::filetime(chrono::Utc::now().timestamp_millis()),
        );
        let resp = self
            .http
            .post(&url)
            .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(AUTHORIZATION, format!("NTLM {}", b64.encode(&auth)))
            .body(body)
            .send()
            .await
            .map_err(|e| self.transport(&e))?;
        let status = resp.status();
        let bytes = resp.bytes().await.map_err(|e| self.transport(&e))?;
        match status {
            s if s.is_success() => token_of(&bytes),
            StatusCode::UNAUTHORIZED | StatusCode::BAD_REQUEST => Err(Error::Refused),
            s => Err(Error::Status(s.as_u16())),
        }
    }

    /// A call with the token; a token the gateway refuses is renewed once.
    async fn call(&self, method: reqwest::Method, path: &str, query: &[(&str, &str)], body: Option<&Value>) -> Result<Bytes, Error> {
        for attempt in 0..2 {
            let token = self.token().await?;
            let mut req = self
                .http
                .request(method.clone(), format!("{}/API/rest/v1{path}", self.endpoint.base()))
                .query(query)
                .header(AUTHORIZATION, format!("Bearer {token}"));
            if let Some(b) = body {
                req = req.json(b);
            }
            let resp = req.send().await.map_err(|e| self.transport(&e))?;
            let status = resp.status();
            debug!(xprotect = %self.endpoint.base(), path, status = status.as_u16(), "XProtect API");
            let bytes = resp.bytes().await.map_err(|e| self.transport(&e))?;
            match status {
                s if s.is_success() => return Ok(bytes),
                StatusCode::UNAUTHORIZED if attempt == 0 => self.forget_token(&token).await,
                StatusCode::UNAUTHORIZED => return Err(Error::Refused),
                StatusCode::FORBIDDEN => return Err(Error::Forbidden),
                StatusCode::NOT_FOUND => return Err(Error::NotFound(path.to_string())),
                StatusCode::BAD_REQUEST => {
                    let v: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
                    return Err(Error::Unsupported(error_text(&v).unwrap_or_else(|| "a bad request".into())));
                }
                s => return Err(Error::Status(s.as_u16())),
            }
        }
        Err(Error::Refused)
    }

    async fn get_json(&self, path: &str, query: &[(&str, &str)]) -> Result<Value, Error> {
        let b = self.call(reqwest::Method::GET, path, query, None).await?;
        serde_json::from_slice(&b).map_err(|_| Error::Bad(format!("{path} isn't JSON")))
    }

    /// Every camera, disabled ones too (listed off), sorted by name (cached
    /// for `cameras_fresh`). The first call is the login's one try.
    pub async fn cameras(&self) -> Result<Vec<Camera>, Error> {
        let mut cached = self.cameras.lock().await;
        if let Some((at, c)) = cached.as_ref()
            && at.elapsed() < self.timing.cameras_fresh
        {
            return Ok(c.clone());
        }
        let v = self.get_json("/cameras", &[("disabled", "")]).await?;
        let mut out: Vec<Camera> = v["array"].as_array().into_iter().flatten().filter_map(camera_of).collect();
        out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.id.cmp(&b.id)));
        out.dedup_by(|a, b| a.id == b.id);
        *cached = Some((Instant::now(), out.clone()));
        Ok(out)
    }

    pub async fn streams(&self, camera: &str) -> Result<Vec<StreamRef>, Error> {
        match self.get_json(&format!("/cameras/{camera}/streams"), &[]).await {
            Ok(v) => Ok(streams_of(&v)),
            // A camera whose streams the user can't read: the default one.
            Err(Error::NotFound(_) | Error::Forbidden) => Ok(Vec::new()),
            Err(e) => Err(e),
        }
    }

    /// The hardware's model (`AXIS P3245-LVE`), when the user may read it.
    pub async fn model(&self, hardware: &str) -> Option<String> {
        let v = self.get_json(&format!("/hardware/{hardware}"), &[]).await.ok()?;
        v["data"]["model"].as_str().filter(|m| !m.trim().is_empty()).map(str::to_string)
    }

    /// A JPEG from the camera's live stream (the `JpegGetLive` task).
    pub async fn snapshot(&self, camera: &str) -> Result<Bytes, Error> {
        let b = self
            .call(
                reqwest::Method::POST,
                &format!("/cameras/{camera}"),
                &[("task", "JpegGetLive")],
                Some(&json!({})),
            )
            .await?;
        let v: Value = serde_json::from_slice(&b).map_err(|_| Error::Bad("the picture isn't JSON".into()))?;
        let data = v["result"]["jpegDataAsBase64"]
            .as_str()
            .or(v["data"]["jpegDataAsBase64"].as_str())
            .ok_or_else(|| Error::Bad("no picture in the answer".into()))?;
        let jpeg = base64::engine::general_purpose::STANDARD
            .decode(data.trim())
            .map_err(|_| Error::Bad("the picture isn't base64".into()))?;
        if !jpeg.starts_with(&[0xff, 0xd8]) {
            return Err(Error::Bad("the picture isn't a JPEG".into()));
        }
        Ok(Bytes::from(jpeg))
    }

    /// Event types' names by id (lower case), read once.
    pub async fn event_types(&self) -> HashMap<String, String> {
        let mut cached = self.event_types.lock().await;
        if let Some(m) = cached.as_ref() {
            return m.clone();
        }
        let Ok(v) = self.get_json("/eventTypes", &[]).await else {
            return HashMap::new();
        };
        let map: HashMap<String, String> = v["array"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|t| {
                Some((
                    t["id"].as_str()?.to_ascii_lowercase(),
                    t["displayName"].as_str().or(t["name"].as_str())?.to_string(),
                ))
            })
            .collect();
        *cached = Some(map.clone());
        map
    }

    /// Starts a WebRTC session for `camera` (its `stream`, or the default
    /// live one): `deviceId` first (sound from the related microphone),
    /// `cameraId` on a server older than 2025 R2, which refuses the first.
    pub async fn start_session(&self, camera: &str, stream: Option<&str>, audio: bool) -> Result<Session, Error> {
        let forms = match self.form() {
            Some(f) => vec![f],
            None => vec![SessionForm::Device, SessionForm::Camera],
        };
        let mut last = Error::Bad("no session".into());
        for form in forms {
            let mut body = json!({ "resolution": "notInUse", "includeAudio": audio && form == SessionForm::Device });
            body[match form {
                SessionForm::Device => "deviceId",
                SessionForm::Camera => "cameraId",
            }] = json!(camera);
            if let Some(s) = stream {
                body["streamId"] = json!(s);
            }
            match self.call(reqwest::Method::POST, "/webRTC/session", &[], Some(&body)).await {
                Ok(b) => {
                    let v: Value = serde_json::from_slice(&b).map_err(|_| Error::Bad("the session isn't JSON".into()))?;
                    let id = v["sessionId"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .ok_or_else(|| Error::Bad("no session id".into()))?;
                    let offer = v["offerSDP"]
                        .as_str()
                        .and_then(sdp_of)
                        .ok_or_else(|| Error::Bad("no offer".into()))?;
                    *self.form.lock().expect("poisoned") = Some(form);
                    return Ok(Session { id: id.to_string(), offer });
                }
                Err(Error::Unsupported(why)) if form == SessionForm::Device => {
                    debug!(xprotect = %self.endpoint.base(), %why, "XProtect: no deviceId sessions; cameraId (video only)");
                    last = Error::Unsupported(why);
                }
                Err(e) => return Err(e),
            }
        }
        Err(last)
    }

    /// The hub's answer, as `RTCSessionDescription`'s JSON.
    pub async fn answer(&self, session: &str, sdp: &str) -> Result<(), Error> {
        let answer = json!({ "type": "answer", "sdp": sdp }).to_string();
        self.call(
            reqwest::Method::PATCH,
            &format!("/webRTC/session/{session}"),
            &[],
            Some(&json!({ "answerSDP": answer })),
        )
        .await
        .map(|_| ())
    }

    /// A session's new token, before its old one runs out.
    pub async fn renew_session(&self, session: &str) -> Result<(), Error> {
        let token = self.token().await?;
        self.call(
            reqwest::Method::PATCH,
            &format!("/webRTC/session/{session}"),
            &[],
            Some(&json!({ "token": token })),
        )
        .await
        .map(|_| ())
    }

    pub async fn send_candidates(&self, session: &str, candidates: &[String]) -> Result<(), Error> {
        self.call(
            reqwest::Method::POST,
            &format!("/webRTC/iceCandidates/{session}"),
            &[],
            Some(&json!({ "sessionId": session, "candidates": candidates })),
        )
        .await
        .map(|_| ())
    }

    /// The server's candidates so far (as lines).
    pub async fn candidates(&self, session: &str) -> Result<Vec<String>, Error> {
        let v = self.get_json(&format!("/webRTC/iceCandidates/{session}"), &[]).await?;
        Ok(v["candidates"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter_map(candidate_of)
            .collect())
    }

    /// The Events and State WebSocket's address.
    pub fn events_url(&self) -> String {
        format!("{}/api/ws/events/v1", self.endpoint.ws_base())
    }
}

/// An API error's words (`{"httpCode", "details": [{"errorText"}]}`).
pub fn error_text(v: &Value) -> Option<String> {
    v["details"]
        .as_array()
        .and_then(|d| d.iter().find_map(|e| e["errorText"].as_str()))
        .or(v["error"]["errorText"].as_str())
        .or(v["error_description"].as_str())
        .or(v["message"].as_str())
        .map(str::to_string)
}

/// Whether an XProtect API Gateway answers at `ep` without a login: its
/// identity provider's OpenID configuration names a token endpoint.
pub async fn hello(ep: &Endpoint, trust: &Trust, timeout: Duration) -> Result<(), String> {
    let http = camstead_bridge::http_client(trust, timeout)?;
    let resp = http
        .get(format!("{}/API/IDP/.well-known/openid-configuration", ep.base()))
        .send()
        .await
        .map_err(|e| camstead_bridge::transport_error(&e))?;
    let status = resp.status();
    let v: Value = resp.json().await.unwrap_or(Value::Null);
    if status.is_success() && v["token_endpoint"].as_str().is_some_and(|t| t.contains("/connect/token")) {
        Ok(())
    } else {
        Err(format!(
            "its identity provider answered {}: not an XProtect API Gateway",
            status.as_u16()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cameras_and_streams_as_the_api_has_them() {
        let c = camera_of(&json!({
            "id": "638BC8F1-CF28-4329-B8E6-5BBA37BDB48F", "displayName": "Front door", "name": "Front door",
            "enabled": true, "channel": 0,
            "relations": { "self": { "type": "cameras", "id": "638bc8f1-cf28-4329-b8e6-5bba37bdb48f" },
                           "parent": { "type": "hardware", "id": "965C4A97-449A-4B4B-B772-E50E7B44F700" } }
        }))
        .unwrap();
        assert_eq!(
            (c.id.as_str(), c.name.as_str(), c.enabled, c.hardware.as_deref()),
            (
                "638bc8f1-cf28-4329-b8e6-5bba37bdb48f",
                "Front door",
                true,
                Some("965c4a97-449a-4b4b-b772-e50e7b44f700")
            )
        );
        assert!(camera_of(&json!({ "displayName": "no id" })).is_none());
        let s = streams_of(&json!({ "array": [{ "displayName": "Video stream 1", "stream": [
            { "name": "Video stream 1", "streamReferenceId": "28DC44C3-079E-4C94-8EC9-60363451EB40", "liveDefault": false },
            { "name": "Video stream 2", "streamReferenceId": "28DC44C3-079E-4C94-8EC9-60363451EB41", "liveDefault": true }
        ] }] }));
        assert_eq!(s.len(), 2);
        let (main, sub) = main_and_sub(&s);
        assert_eq!(main.as_deref(), Some("28dc44c3-079e-4c94-8ec9-60363451eb41"));
        assert_eq!(sub.as_deref(), Some("28dc44c3-079e-4c94-8ec9-60363451eb40"));
        assert_eq!(main_and_sub(&s[..1]), (Some(s[0].id.clone()), None));
        assert_eq!(main_and_sub(&[]), (None, None));
    }

    #[test]
    fn sdp_and_candidates_either_way() {
        assert_eq!(
            sdp_of(r#"{"type":"offer","sdp":"v=0\r\no=- 1 1 IN IP4 0.0.0.0\r\n"}"#).unwrap(),
            "v=0\r\no=- 1 1 IN IP4 0.0.0.0\r\n"
        );
        assert_eq!(sdp_of("v=0\r\n").unwrap(), "v=0");
        assert!(sdp_of("hello").is_none());
        let c = "candidate:1 1 udp 2130706431 192.168.1.20 50000 typ host";
        assert_eq!(candidate_of(&candidate_json(c, "0")).unwrap(), c);
        assert_eq!(candidate_of(&format!("a={c}")).unwrap(), c);
        let j: Value = serde_json::from_str(&candidate_json(c, "video0")).unwrap();
        assert_eq!((j["sdpMid"].as_str(), j["sdpMLineIndex"].as_u64()), (Some("video0"), Some(0)));
    }

    #[test]
    fn whose_login() {
        assert_eq!(User::of("viewer"), User::Basic("viewer".into()));
        assert_eq!(
            User::of(r" CORP\anna "),
            User::Windows {
                domain: "CORP".into(),
                name: "anna".into()
            }
        );
        assert!(User::of(r".\anna").is_windows());
        assert_eq!(format!("{:?}", User::of("secret-name")), "Basic");
    }

    #[test]
    fn errors_in_words() {
        assert_eq!(
            error_text(&json!({ "httpCode": 400, "details": [{ "errorText": "deviceId not supported" }] })).as_deref(),
            Some("deviceId not supported")
        );
        assert_eq!(DriverError::from(Error::Refused), DriverError::AuthFailed);
        assert!(matches!(DriverError::from(Error::Forbidden), DriverError::Unsupported(_)));
    }
}
