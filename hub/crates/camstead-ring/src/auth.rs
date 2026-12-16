//! Ring's sign-in and the account its cameras share.
//!
//! Ported from ring-client-api's `rest-client.ts` (MIT, see NOTICE): the
//! OAuth endpoint and client id, the `2fa-support` / `2fa-code` /
//! `hardware_id` headers, `412` asking for the code (`tsv_state`), `400
//! Verification Code…` refusing it, and the refresh token wrapped with the
//! hardware id as base64 JSON (`{"rt","hid"}`), so the hub stays the same
//! "device" to Ring across restarts.
//!
//! The account's password is sent once (with its code) and never kept.
//! What the hub keeps is the [`Login`]: Ring's refresh token and the
//! hardware id. Ring answers every refresh with a new refresh token; the
//! newest goes out on [`Account::login_updates`] for the hub to store in
//! place of the old one. Neither is ever logged.

use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use camstead_core::driver::{DriverError, MakerCloudError};

/// The maker's name in the hub's errors (`maker_code_needed`, …).
pub const MAKER: &str = "Ring";
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::broadcast;
use tokio::time::Instant;
use tracing::{debug, info, warn};
use url::Url;

/// What Ring's own Android app sends; Ring's signalling closes a socket
/// without one.
pub const USER_AGENT: &str = "android:com.ringapp";
const CLIENT_ID: &str = "ring_official_android";
/// `api_version` of the session the hub opens (ring-client-api's).
pub const API_VERSION: u32 = 11;
/// Every call to Ring's cloud: one that doesn't answer in this is the
/// camera offline (the app's "short offline state"), never a long wait.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(12);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);
/// An access token is refreshed this long before Ring says it expires.
const EXPIRY_MARGIN: Duration = Duration::from_secs(60);

/// Where Ring's cloud answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoints {
    /// The OAuth token endpoint.
    pub oauth: Url,
    /// `clients_api/` (devices, sessions, events, siren, light).
    pub clients: Url,
    /// The app API (`clap/ticket/…` for live view).
    pub app: Url,
    /// Snapshots (`next/{id}`).
    pub snapshots: Url,
    /// The live-view signalling WebSocket.
    pub signalling: Url,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self::ring()
    }
}

impl Endpoints {
    /// Ring's own (ring-client-api's `rest-client.ts`, `webrtc-connection.ts`).
    pub fn ring() -> Self {
        let u = |s: &str| Url::parse(s).expect("a valid URL");
        Self {
            oauth: u("https://oauth.ring.com/oauth/token"),
            clients: u("https://api.ring.com/clients_api/"),
            app: u("https://prd-api-us.prd.rings.solutions/api/v1/"),
            snapshots: u("https://app-snaps.ring.com/snapshots/"),
            signalling: u("wss://api.prod.signalling.ring.devices.a2z.com:443/ws"),
        }
    }

    /// Everything under one address (the fake cloud, QA): `/oauth/token`,
    /// `/clients_api/`, `/api/v1/`, `/snapshots/` and the WebSocket `/ws`.
    pub fn at(base: &Url) -> Self {
        let join = |p: &str| base.join(p).expect("a path under the base");
        let mut ws = join("ws");
        let scheme = if base.scheme() == "https" { "wss" } else { "ws" };
        ws.set_scheme(scheme).expect("ws or wss");
        Self {
            oauth: join("oauth/token"),
            clients: join("clients_api/"),
            app: join("api/v1/"),
            snapshots: join("snapshots/"),
            signalling: ws,
        }
    }

    /// Whether this is Ring's own cloud (not a test's).
    pub fn is_ring(&self) -> bool {
        *self == Self::ring()
    }
}

/// What the hub keeps for an account, as each of its cameras' password:
/// Ring's refresh token and the hardware id Ring knows the hub by.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Login {
    /// The refresh token.
    pub rt: String,
    /// A random UUID made at the first sign-in, sent as `hardware_id`.
    pub hid: String,
}

impl fmt::Debug for Login {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Login").field("hid", &self.hid).finish_non_exhaustive()
    }
}

impl Login {
    /// As stored: base64 of `{"rt","hid"}` (ring-client-api's form).
    pub fn encode(&self) -> String {
        B64.encode(serde_json::to_vec(self).expect("serializable"))
    }

    /// A login the hub kept (base64 of `{"rt","hid"}`, both set), never
    /// an account's password: how a camera moved to another hub comes.
    pub fn decode_kept(raw: &str) -> Option<Self> {
        let bytes = B64.decode(raw.trim()).ok()?;
        let login: Login = serde_json::from_slice(&bytes).ok()?;
        (!login.rt.is_empty() && !login.hid.is_empty()).then_some(login)
    }

    /// The stored form; a bare refresh token gets a new hardware id.
    pub fn decode(raw: &str) -> Option<Self> {
        let raw = raw.trim();
        if raw.is_empty() {
            return None;
        }
        if let Ok(bytes) = B64.decode(raw)
            && let Ok(login) = serde_json::from_slice::<Login>(&bytes)
            && !login.rt.is_empty()
        {
            return Some(Self {
                hid: if login.hid.is_empty() { new_hardware_id() } else { login.hid },
                ..login
            });
        }
        Some(Self {
            rt: raw.to_string(),
            hid: new_hardware_id(),
        })
    }
}

/// A hardware id for a first sign-in.
pub fn new_hardware_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// An access token and when to stop using it.
#[derive(Clone)]
pub struct Token {
    pub access: String,
    pub refresh_at: Instant,
}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Token")
            .field("refresh_at", &self.refresh_at)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AuthError {
    /// Ring sent the two-step code: where to, as the app shows it.
    #[error("Ring sent a code to {0}")]
    NeedsCode(String),
    #[error("Ring refused that code")]
    WrongCode,
    #[error("Ring refused the email or password")]
    Refused,
    /// The refresh token isn't accepted any more (signed out elsewhere,
    /// password changed, or removed in Ring's Control Center).
    #[error("Ring no longer accepts the hub's sign-in")]
    Revoked,
    #[error("Ring holds codes back for a while")]
    RateLimited,
    #[error("Ring's cloud didn't answer: {0}")]
    Offline(String),
    #[error("Ring: {0}")]
    Other(String),
}

impl From<AuthError> for DriverError {
    fn from(e: AuthError) -> Self {
        match e {
            AuthError::NeedsCode(to) => DriverError::maker(MAKER, MakerCloudError::CodeNeeded(to)),
            AuthError::WrongCode => DriverError::maker(MAKER, MakerCloudError::CodeWrong),
            AuthError::Refused | AuthError::Revoked => DriverError::AuthFailed,
            // Ring allows 10 codes in 10 minutes.
            AuthError::RateLimited => DriverError::LockedOut(Some(600)),
            AuthError::Offline(m) => DriverError::maker(MAKER, MakerCloudError::Unreachable(m)),
            AuthError::Other(m) => DriverError::Other(m),
        }
    }
}

/// An HTTP client for Ring's cloud: short timeouts, Ring app's user agent.
pub fn http_client() -> reqwest::Client {
    camstead_core::tls::http_client(|b| b.timeout(REQUEST_TIMEOUT).connect_timeout(CONNECT_TIMEOUT).user_agent(USER_AGENT))
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default)]
    expires_in: Option<u64>,
    refresh_token: String,
}

/// One OAuth grant. `refreshing`: a refresh-token grant (a refusal is a
/// revoked token, not a wrong password).
async fn grant(
    http: &reqwest::Client,
    ep: &Endpoints,
    body: Value,
    code: Option<&str>,
    hid: &str,
    refreshing: bool,
) -> Result<(String, Token), AuthError> {
    let mut body = body;
    body["client_id"] = json!(CLIENT_ID);
    body["scope"] = json!("client");
    let sent = http
        .post(ep.oauth.clone())
        .header("2fa-support", "true")
        .header("2fa-code", code.unwrap_or(""))
        .header("hardware_id", hid)
        .json(&body)
        .send()
        .await
        .map_err(|e| AuthError::Offline(without_url(e)))?;
    let status = sent.status();
    let text = sent.text().await.map_err(|e| AuthError::Offline(without_url(e)))?;
    if status.is_success() {
        let t: TokenResponse = serde_json::from_str(&text).map_err(|_| AuthError::Other("an answer without a token".into()))?;
        let lifetime = Duration::from_secs(t.expires_in.unwrap_or(3600).max(120));
        let token = Token {
            access: t.access_token,
            refresh_at: Instant::now() + lifetime - EXPIRY_MARGIN,
        };
        return Ok((t.refresh_token, token));
    }
    let said: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    let error = said["error"].as_str().unwrap_or_default();
    let description = said["error_description"].as_str().unwrap_or_default();
    match status.as_u16() {
        // ring-client-api: 412 asks for the code; `tsv_state` says how it went.
        412 => Err(AuthError::NeedsCode(sent_to(&said))),
        400 if error.starts_with("Verification Code") => Err(AuthError::WrongCode),
        429 => Err(AuthError::RateLimited),
        _ if description.contains("too many requests") => Err(AuthError::RateLimited),
        400 | 401 | 403 if refreshing => Err(AuthError::Revoked),
        400 | 401 | 403 => Err(AuthError::Refused),
        s if s >= 500 => Err(AuthError::Offline(format!("Ring answered {s}"))),
        s => Err(AuthError::Other(format!("Ring answered {s}"))),
    }
}

/// Where Ring says it sent the code, as the app shows it (ADR 0060's
/// `sentTo`): Ring's masked phone or email, masked again; empty for TOTP.
fn sent_to(said: &Value) -> String {
    let to = said["phone"].as_str().map(str::trim).filter(|p| !p.is_empty());
    match (said["tsv_state"].as_str(), to) {
        // An authenticator app's code isn't sent anywhere: nothing to say
        // (the app then says "Ring sent you a code").
        (Some("totp"), _) => String::new(),
        (_, Some(to)) if to.contains('@') => camstead_cloudkeys::policy::mask(to),
        // Ring masks the phone itself (`+1xxxxxxxx89`): its last two digits.
        (_, Some(to)) => {
            let digits: Vec<char> = to.chars().filter(char::is_ascii_digit).collect();
            match digits.len() {
                n if n >= 2 => format!("***{}", digits[n - 2..].iter().collect::<String>()),
                _ => "your phone".into(),
            }
        }
        (Some("email"), None) => "your email".into(),
        _ => "your phone".into(),
    }
}

/// An error without its URL (which may carry a ticket).
pub(crate) fn without_url(e: reqwest::Error) -> String {
    if e.is_timeout() {
        "no answer in time".into()
    } else if e.is_connect() {
        "no connection".into()
    } else {
        e.without_url().to_string()
    }
}

/// Signs in with the account's email and password, and the code Ring sent
/// when it asked for one. `hid`: the hardware id to sign in as (a new one
/// for a first sign-in; the account's own when signing in again).
pub async fn sign_in(
    http: &reqwest::Client,
    ep: &Endpoints,
    email: &str,
    password: &str,
    code: Option<&str>,
    hid: &str,
) -> Result<(Login, Token), AuthError> {
    let code = code.map(str::trim).filter(|c| !c.is_empty());
    let body = json!({ "grant_type": "password", "username": email.trim(), "password": password });
    let (rt, token) = grant(http, ep, body, code, hid, false).await?;
    info!(hardware = %short(hid), "signed in to Ring");
    Ok((Login { rt, hid: hid.to_string() }, token))
}

/// A new access token for `login`; Ring answers with a new refresh token too.
pub async fn refresh(http: &reqwest::Client, ep: &Endpoints, login: &Login) -> Result<(Login, Token), AuthError> {
    let body = json!({ "grant_type": "refresh_token", "refresh_token": login.rt });
    let (rt, token) = grant(http, ep, body, None, &login.hid, true).await?;
    Ok((
        Login {
            rt,
            hid: login.hid.clone(),
        },
        token,
    ))
}

fn short(hid: &str) -> &str {
    &hid[..hid.len().min(8)]
}

/// An account's sign-in, shared by its cameras: the newest login, the
/// access token, and the refreshes in turn.
pub struct Account {
    http: reqwest::Client,
    ep: Endpoints,
    state: Mutex<State>,
    refreshing: tokio::sync::Mutex<()>,
    updates: broadcast::Sender<String>,
}

struct State {
    login: Login,
    token: Option<Token>,
    /// Ring refused the refresh token: nothing is tried again until the
    /// owner signs in again ([`Account::replace`]).
    revoked: bool,
    session: bool,
}

impl fmt::Debug for Account {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Account").finish_non_exhaustive()
    }
}

/// Which body a request sends.
pub enum Body {
    None,
    Json(Value),
}

impl Account {
    pub fn new(http: reqwest::Client, ep: Endpoints, login: Login, token: Option<Token>) -> Arc<Self> {
        Arc::new(Self {
            http,
            ep,
            state: Mutex::new(State {
                login,
                token,
                revoked: false,
                session: false,
            }),
            refreshing: tokio::sync::Mutex::new(()),
            updates: broadcast::channel(8).0,
        })
    }

    pub fn endpoints(&self) -> &Endpoints {
        &self.ep
    }

    pub fn http(&self) -> &reqwest::Client {
        &self.http
    }

    /// The newest login (the stored form is [`Login::encode`]).
    pub fn login(&self) -> Login {
        self.state.lock().expect("poisoned").login.clone()
    }

    /// Each new login Ring gave (encoded), for the hub to store.
    pub fn login_updates(&self) -> broadcast::Receiver<String> {
        self.updates.subscribe()
    }

    /// Ring refused the refresh token.
    pub fn revoked(&self) -> bool {
        self.state.lock().expect("poisoned").revoked
    }

    /// A fresh sign-in replaces the account's login (signing in again).
    pub fn replace(&self, login: Login, token: Token) {
        {
            let mut s = self.state.lock().expect("poisoned");
            s.login = login.clone();
            s.token = Some(token);
            s.revoked = false;
        }
        let _ = self.updates.send(login.encode());
    }

    /// The stored login changed under the account (the hub stored a newer
    /// one, from another camera's restore): take it if it isn't ours.
    pub fn offer(&self, login: Login) {
        let mut s = self.state.lock().expect("poisoned");
        if s.login != login && s.revoked {
            s.login = login;
            s.token = None;
            s.revoked = false;
        }
    }

    /// An access token, refreshed when it's about to expire.
    pub async fn access_token(&self) -> Result<String, AuthError> {
        if let Some(t) = self.valid_token()? {
            return Ok(t);
        }
        let _turn = self.refreshing.lock().await;
        // Another caller may have refreshed while this one waited.
        if let Some(t) = self.valid_token()? {
            return Ok(t);
        }
        let login = self.login();
        match refresh(&self.http, &self.ep, &login).await {
            Ok((next, token)) => {
                let changed = next.rt != login.rt;
                {
                    let mut s = self.state.lock().expect("poisoned");
                    s.login = next.clone();
                    s.token = Some(token.clone());
                }
                if changed {
                    debug!(hardware = %short(&next.hid), "Ring turned the refresh token over");
                    let _ = self.updates.send(next.encode());
                }
                Ok(token.access)
            }
            Err(AuthError::Revoked) => {
                warn!(hardware = %short(&login.hid), "Ring no longer accepts the hub's sign-in; sign in to Ring again");
                self.state.lock().expect("poisoned").revoked = true;
                Err(AuthError::Revoked)
            }
            Err(e) => Err(e),
        }
    }

    fn valid_token(&self) -> Result<Option<String>, AuthError> {
        let s = self.state.lock().expect("poisoned");
        if s.revoked {
            return Err(AuthError::Revoked);
        }
        Ok(s.token.as_ref().filter(|t| Instant::now() < t.refresh_at).map(|t| t.access.clone()))
    }

    fn forget_token(&self, used: &str) {
        let mut s = self.state.lock().expect("poisoned");
        if s.token.as_ref().is_some_and(|t| t.access == used) {
            s.token = None;
        }
    }

    /// Opens the account's session once (ring-client-api does before its
    /// other calls: it ties the hardware id to the account).
    async fn ensure_session(&self, access: &str) {
        if self.state.lock().expect("poisoned").session {
            return;
        }
        let hid = self.login().hid;
        let url = self.ep.clients.join("session").expect("a path");
        let body = json!({
            "device": {
                "hardware_id": hid,
                "metadata": { "api_version": API_VERSION, "device_model": "Camstead hub" },
                "os": "android",
            }
        });
        match self
            .http
            .post(url)
            .bearer_auth(access)
            .header("hardware_id", &hid)
            .json(&body)
            .send()
            .await
        {
            Ok(r) if r.status().is_success() => self.state.lock().expect("poisoned").session = true,
            Ok(r) => debug!(status = %r.status(), "Ring's session wasn't opened"),
            Err(e) => debug!("Ring's session wasn't opened: {}", without_url(e)),
        }
    }

    /// A call to Ring's cloud with the access token. A `401` refreshes
    /// the token and tries once more.
    pub async fn send(&self, method: reqwest::Method, url: Url, body: Body, accept: &str) -> Result<reqwest::Response, ApiError> {
        for attempt in 0..2 {
            let access = self.access_token().await.map_err(ApiError::Auth)?;
            self.ensure_session(&access).await;
            let hid = self.login().hid;
            let mut req = self
                .http
                .request(method.clone(), url.clone())
                .bearer_auth(&access)
                .header("hardware_id", hid)
                .header("accept", accept);
            if let Body::Json(v) = &body {
                req = req.json(v);
            }
            let r = req.send().await.map_err(|e| ApiError::Offline(without_url(e)))?;
            match r.status().as_u16() {
                401 if attempt == 0 => {
                    self.forget_token(&access);
                    continue;
                }
                401 => return Err(ApiError::Auth(AuthError::Revoked)),
                404 => return Err(ApiError::NotFound),
                s if s >= 500 => return Err(ApiError::Offline(format!("Ring answered {s}"))),
                s if !(200..300).contains(&s) => return Err(ApiError::Status(s)),
                _ => return Ok(r),
            }
        }
        Err(ApiError::Auth(AuthError::Revoked))
    }

    pub async fn get_json<T: serde::de::DeserializeOwned>(&self, url: Url) -> Result<T, ApiError> {
        let r = self.send(reqwest::Method::GET, url, Body::None, "application/json").await?;
        r.json()
            .await
            .map_err(|e| ApiError::Other(format!("Ring's answer didn't read: {}", without_url(e))))
    }
}

/// A call to Ring's cloud that failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ApiError {
    #[error(transparent)]
    Auth(AuthError),
    #[error("Ring's cloud didn't answer: {0}")]
    Offline(String),
    #[error("Ring doesn't have that")]
    NotFound,
    #[error("Ring answered {0}")]
    Status(u16),
    #[error("{0}")]
    Other(String),
}

impl From<ApiError> for DriverError {
    fn from(e: ApiError) -> Self {
        match e {
            ApiError::Auth(a) => a.into(),
            ApiError::Offline(m) => DriverError::maker(MAKER, MakerCloudError::Unreachable(m)),
            ApiError::NotFound => DriverError::Offline("Ring no longer has this device".into()),
            ApiError::Status(s) => DriverError::Other(format!("Ring answered {s}")),
            ApiError::Other(m) => DriverError::Other(m),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_login_round_trips_and_hides_its_token() {
        let login = Login {
            rt: "rt-secret-value".into(),
            hid: "0f1e2d3c-0000-4000-8000-000000000001".into(),
        };
        let raw = login.encode();
        assert!(!raw.contains("rt-secret"));
        assert_eq!(Login::decode_kept(&raw), Some(login.clone()));
        assert_eq!(Login::decode_kept("Fake-ring-pass-1"), None, "a password isn't a kept login");
        assert_eq!(Login::decode(&raw), Some(login.clone()));
        assert!(!format!("{login:?}").contains("rt-secret"));
        // A bare token (ring-client-api's older form) gets a hardware id.
        let bare = Login::decode("just-a-token").unwrap();
        assert_eq!(bare.rt, "just-a-token");
        assert_eq!(bare.hid.len(), 36);
        assert_eq!(Login::decode("  "), None);
    }

    #[test]
    fn endpoints_under_one_address() {
        let ep = Endpoints::at(&Url::parse("http://127.0.0.1:18800/").unwrap());
        assert_eq!(ep.oauth.as_str(), "http://127.0.0.1:18800/oauth/token");
        assert_eq!(
            ep.clients.join("ring_devices").unwrap().as_str(),
            "http://127.0.0.1:18800/clients_api/ring_devices"
        );
        assert_eq!(ep.signalling.as_str(), "ws://127.0.0.1:18800/ws");
        assert!(Endpoints::ring().is_ring() && !ep.is_ring());
    }

    #[test]
    fn errors_map_to_the_hubs() {
        assert_eq!(
            DriverError::from(AuthError::NeedsCode("***00".into())),
            DriverError::maker("Ring", MakerCloudError::CodeNeeded("***00".into()))
        );
        assert_eq!(
            DriverError::from(AuthError::WrongCode),
            DriverError::maker("Ring", MakerCloudError::CodeWrong)
        );
        assert_eq!(sent_to(&json!({"tsv_state": "sms", "phone": "+1xxxxxxxx89"})), "***89");
        assert_eq!(sent_to(&json!({"tsv_state": "totp"})), "");
        assert_eq!(DriverError::from(AuthError::Revoked), DriverError::AuthFailed);
        assert_eq!(DriverError::from(AuthError::RateLimited), DriverError::LockedOut(Some(600)));
    }
}
