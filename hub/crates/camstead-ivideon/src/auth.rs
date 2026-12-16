//! Ivideon's sign-in and the account its cameras share.
//!
//! Ivideon's web app signs in with OAuth 2.0's password grant: `POST
//! /auth/oauth/token?client_id=web-client` (Ivideon's own web client, with
//! no secret) on `openapi-alpha-eu01.ivideon.com`, a form of `grant_type=
//! password`, `username`, `password`, `trusted_device`, `client_version`,
//! `device_type` and `device_instance_id`. The answer: `access_token`,
//! `refresh_token`, `expires_in`, `owner_id` and `api_host`, the address the
//! account's API answers on. The refresh is the same call with
//! `grant_type=refresh_token`. (alexanderznamensky's Ivideon integration,
//! MIT, v1.3.1, and Ivideon's own post on Habr, 2016; ivideon-php,
//! GPL-3.0, read for facts only; no code copied.)
//!
//! The account's password goes to Ivideon's token endpoint only, once, and
//! is never kept. What the hub keeps is the [`Login`]: the refresh token,
//! the owner id, the API's host and the device id the hub signs in as (a
//! random UUID, so Ivideon sees one trusted device across restarts). The
//! access token stays in memory, refreshed five minutes before it lapses
//! or when Ivideon refuses it; a new refresh token from Ivideon goes out on
//! [`Account::login_updates`] for the hub to store. Nothing here is ever
//! logged.

use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use camstead_core::driver::{DriverError, MakerCloudError};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::broadcast;
use tokio::time::Instant;
use tracing::{debug, warn};
use url::Url;

/// The maker's name in the hub's errors (`maker_cloud_down`, …).
pub const MAKER: &str = "Ivideon";
/// Ivideon's web app's own OAuth client (no secret).
pub const CLIENT_ID: &str = "web-client";
/// The client version the sign-in names (the MIT integration's).
pub const CLIENT_VERSION: &str = "61.0.1";
/// The device type the hub signs in as.
pub const DEVICE_TYPE: &str = "camstead-hub";
/// Every call to Ivideon: one that doesn't answer in this is Ivideon down,
/// never a long wait.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(12);
/// An access token is refreshed this long before Ivideon says it lapses.
const REFRESH_EARLY: Duration = Duration::from_secs(300);
/// When Ivideon names no lifetime.
const DEFAULT_LIFETIME: Duration = Duration::from_secs(3600);
/// The kept login's prefix.
const KEPT: &str = "iv1.";
/// Where the web app's sign-in answers.
pub const AUTH_BASE: &str = "https://openapi-alpha-eu01.ivideon.com/";

/// Where Ivideon answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoints {
    /// The token endpoint's host.
    pub auth: Url,
    /// Every API host Ivideon names is this one instead (the fake, QA).
    pub api: Option<Url>,
    /// Ivideon's domains: an API host or a live stream's address must be in
    /// them.
    pub domains: Vec<String>,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self::ivideon()
    }
}

impl Endpoints {
    /// Ivideon's own cloud.
    pub fn ivideon() -> Self {
        Self {
            auth: Url::parse(AUTH_BASE).expect("a URL"),
            api: None,
            domains: vec!["ivideon.com".into()],
        }
    }

    /// Ivideon at one address (the fake, QA).
    pub fn at(base: &Url) -> Self {
        Self {
            auth: base.clone(),
            api: Some(base.clone()),
            domains: vec![base.host_str().unwrap_or("127.0.0.1").to_string()],
        }
    }

    pub fn is_ivideon(&self) -> bool {
        self.api.is_none()
    }

    fn in_domains(&self, host: &str) -> bool {
        self.domains.iter().any(|d| camstead_cloudkeys::tls::in_domain(host, d))
    }

    /// The API's address for `host` (the token's `api_host`): Ivideon's own
    /// hosts only, over HTTPS; the fake's address in QA.
    pub fn api_base(&self, host: &str) -> Option<Url> {
        if let Some(fixed) = &self.api {
            return Some(fixed.clone());
        }
        let host = host.trim().trim_start_matches("https://").trim_end_matches('/');
        let valid = !host.is_empty() && host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'));
        let url = Url::parse(&format!("https://{host}/")).ok()?;
        (valid && self.in_domains(url.host_str()?)).then_some(url)
    }

    /// Whether a link Ivideon hands out (a live stream's WebSocket, a
    /// preview's redirect) is Ivideon's: its domains, encrypted (the fake
    /// alone may be plain).
    pub fn allows(&self, link: &Url) -> bool {
        let secure = matches!(link.scheme(), "https" | "wss");
        let plain = matches!(link.scheme(), "http" | "ws");
        link.host_str().is_some_and(|h| self.in_domains(h)) && (secure || (plain && !self.is_ivideon()))
    }
}

/// What the hub keeps for an account, as each of its cameras' password.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Login {
    /// The refresh token.
    pub rt: String,
    /// Ivideon's owner id.
    pub owner: String,
    /// The API's host (`api_host`).
    pub api: String,
    /// The device id the hub signs in as.
    pub did: String,
}

impl fmt::Debug for Login {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Login").field("api", &self.api).finish_non_exhaustive()
    }
}

impl Login {
    /// As stored: `iv1.` and base64url of `{"rt","owner","api","did"}`.
    pub fn encode(&self) -> String {
        format!("{KEPT}{}", B64.encode(serde_json::to_vec(self).expect("serializable")))
    }

    /// A login the hub kept, never an account's password.
    pub fn decode_kept(raw: &str) -> Option<Self> {
        let body = raw.trim().strip_prefix(KEPT)?;
        let login: Login = serde_json::from_slice(&B64.decode(body).ok()?).ok()?;
        (!login.rt.is_empty() && !login.owner.is_empty()).then_some(login)
    }
}

/// A device id for a first sign-in.
pub fn new_device_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// An access token and when to refresh it.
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
pub enum Error {
    #[error("Ivideon refused the email or password")]
    Refused,
    /// The refresh token isn't accepted any more (signed out, the password
    /// changed).
    #[error("Ivideon no longer accepts the hub's sign-in")]
    Revoked,
    /// Ivideon asks for a second step (a code) the hub can't answer yet.
    #[error("Ivideon asks for a code at sign-in, which the hub can't send yet")]
    SecondStep,
    #[error("Ivideon didn't answer: {0}")]
    Offline(String),
    #[error("Ivideon answered {0}")]
    Status(u16),
    /// An address outside Ivideon's domains: never followed.
    #[error("Ivideon named an address outside its own")]
    NotIvideon,
    #[error("Ivideon: {0}")]
    Other(String),
}

impl From<Error> for DriverError {
    fn from(e: Error) -> Self {
        match e {
            Error::Refused | Error::Revoked => DriverError::AuthFailed,
            e @ Error::SecondStep => DriverError::Unsupported(e.to_string()),
            Error::Offline(m) => DriverError::maker(MAKER, MakerCloudError::Unreachable(m)),
            Error::Status(s) if s >= 500 => DriverError::maker(MAKER, MakerCloudError::Unreachable(format!("{s}"))),
            e => DriverError::Other(e.to_string()),
        }
    }
}

/// An HTTP client for Ivideon: short timeouts, no redirects followed by
/// themselves, Mozilla's roots on Android.
pub fn http_client() -> reqwest::Client {
    camstead_cloudkeys::http::client(REQUEST_TIMEOUT)
}

/// An error without its URL (which may carry a token).
pub(crate) fn without_url(e: reqwest::Error) -> String {
    if e.is_timeout() {
        "no answer in time".into()
    } else if e.is_connect() {
        "no connection".into()
    } else {
        e.without_url().to_string()
    }
}

/// What a token endpoint's refusal means: a wrong password (or refresh
/// token), or a second step Ivideon wants.
fn refusal(body: &Value) -> Error {
    let code = body["error"].as_str().unwrap_or_default();
    let words = format!("{} {}", code, body["error_description"].as_str().unwrap_or_default()).to_lowercase();
    if code != "invalid_grant"
        && ["otp", "2fa", "two_factor", "two-factor", "confirm", "code_required"]
            .iter()
            .any(|w| words.contains(w))
    {
        return Error::SecondStep;
    }
    Error::Refused
}

/// The token endpoint's answer: the login and the access token.
fn token_answer(v: &Value, did: &str, old: Option<&Login>) -> Result<(Login, Token), Error> {
    let access = v["access_token"].as_str().filter(|s| !s.is_empty());
    let Some(access) = access else {
        return Err(Error::Other("no token in Ivideon's answer".into()));
    };
    let rt = v["refresh_token"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| old.map(|l| l.rt.clone()))
        .ok_or_else(|| Error::Other("no refresh token in Ivideon's answer".into()))?;
    let owner = match &v["owner_id"] {
        Value::String(s) if !s.is_empty() => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => old
            .map(|l| l.owner.clone())
            .ok_or_else(|| Error::Other("no owner in Ivideon's answer".into()))?,
    };
    let api = v["api_host"]
        .as_str()
        .or(v["api5_host"].as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| old.map(|l| l.api.clone()))
        .unwrap_or_else(|| "openapi-alpha-eu01.ivideon.com".into());
    let lifetime = v["expires_in"].as_u64().map(Duration::from_secs).unwrap_or(DEFAULT_LIFETIME);
    let refresh_at = Instant::now() + lifetime.saturating_sub(REFRESH_EARLY).max(Duration::from_secs(30));
    Ok((
        Login {
            rt,
            owner,
            api,
            did: did.to_string(),
        },
        Token {
            access: access.to_string(),
            refresh_at,
        },
    ))
}

async fn token_call(http: &reqwest::Client, ep: &Endpoints, form: &[(&str, &str)]) -> Result<Value, (u16, Value)> {
    let mut url = ep.auth.join("auth/oauth/token").expect("a path");
    url.query_pairs_mut().append_pair("client_id", CLIENT_ID);
    let body = url::form_urlencoded::Serializer::new(String::new()).extend_pairs(form).finish();
    let r = http
        .post(url)
        .header("accept", "application/json")
        .header("content-type", "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .await
        .map_err(|e| (0, Value::String(without_url(e))))?;
    let status = r.status().as_u16();
    let v: Value = r.json().await.unwrap_or(Value::Null);
    if (200..300).contains(&status) { Ok(v) } else { Err((status, v)) }
}

/// Ivideon's sign-in with the account's email and password.
pub async fn sign_in(http: &reqwest::Client, ep: &Endpoints, email: &str, password: &str, did: &str) -> Result<(Login, Token), Error> {
    let form = [
        ("grant_type", "password"),
        ("username", email.trim()),
        ("password", password),
        ("trusted_device", "true"),
        ("client_version", CLIENT_VERSION),
        ("device_type", DEVICE_TYPE),
        ("device_instance_id", did),
    ];
    match token_call(http, ep, &form).await {
        Ok(v) => token_answer(&v, did, None),
        Err((0, Value::String(m))) => Err(Error::Offline(m)),
        Err((400 | 401 | 403, v)) => Err(refusal(&v)),
        Err((s, _)) => Err(Error::Status(s)),
    }
}

/// A new access token from the kept refresh token.
pub async fn refresh(http: &reqwest::Client, ep: &Endpoints, login: &Login) -> Result<(Login, Token), Error> {
    let form = [
        ("grant_type", "refresh_token"),
        ("refresh_token", login.rt.as_str()),
        ("trusted_device", "true"),
        ("client_version", CLIENT_VERSION),
        ("device_type", DEVICE_TYPE),
        ("device_instance_id", login.did.as_str()),
    ];
    match token_call(http, ep, &form).await {
        Ok(v) => token_answer(&v, &login.did, Some(login)),
        Err((0, Value::String(m))) => Err(Error::Offline(m)),
        Err((400 | 401 | 403, _)) => Err(Error::Revoked),
        Err((s, _)) => Err(Error::Status(s)),
    }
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
    /// Ivideon refused the refresh token: nothing is tried again until the
    /// owner signs in again ([`Account::replace`]).
    revoked: bool,
}

impl fmt::Debug for Account {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Account").finish_non_exhaustive()
    }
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

    /// Each new login Ivideon gave (encoded), for the hub to store.
    pub fn login_updates(&self) -> broadcast::Receiver<String> {
        self.updates.subscribe()
    }

    /// Ivideon refused the refresh token.
    pub fn revoked(&self) -> bool {
        self.state.lock().expect("poisoned").revoked
    }

    /// A fresh sign-in replaces the account's login (signing in again).
    pub fn replace(&self, login: Login, token: Token) {
        let changed = {
            let mut s = self.state.lock().expect("poisoned");
            let changed = s.login != login;
            s.login = login.clone();
            s.token = Some(token);
            s.revoked = false;
            changed
        };
        if changed {
            let _ = self.updates.send(login.encode());
        }
    }

    /// The stored login changed under the account (another camera's
    /// restore): taken if this one was refused.
    pub fn offer(&self, login: Login) {
        let mut s = self.state.lock().expect("poisoned");
        if s.login != login && s.revoked {
            s.login = login;
            s.token = None;
            s.revoked = false;
        }
    }

    /// The API's address, from the login's host.
    pub fn api_base(&self) -> Result<Url, Error> {
        let host = self.state.lock().expect("poisoned").login.api.clone();
        self.ep.api_base(&host).ok_or(Error::NotIvideon)
    }

    /// An access token: the one in memory while it's young, else a refresh.
    pub async fn access_token(&self) -> Result<String, Error> {
        if let Some(t) = self.valid_token()? {
            return Ok(t);
        }
        let _turn = self.refreshing.lock().await;
        if let Some(t) = self.valid_token()? {
            return Ok(t);
        }
        let login = self.login();
        match refresh(&self.http, &self.ep, &login).await {
            Ok((next, token)) => {
                let changed = next != login;
                {
                    let mut s = self.state.lock().expect("poisoned");
                    s.login = next.clone();
                    s.token = Some(token.clone());
                }
                debug!(turned_over = changed, "Ivideon refreshed the access token");
                if changed {
                    let _ = self.updates.send(next.encode());
                }
                Ok(token.access)
            }
            Err(Error::Revoked) => {
                warn!("Ivideon no longer accepts the hub's sign-in; sign in to Ivideon again");
                self.state.lock().expect("poisoned").revoked = true;
                Err(Error::Revoked)
            }
            Err(e) => Err(e),
        }
    }

    fn valid_token(&self) -> Result<Option<String>, Error> {
        let s = self.state.lock().expect("poisoned");
        if s.revoked {
            return Err(Error::Revoked);
        }
        Ok(s.token.as_ref().filter(|t| Instant::now() < t.refresh_at).map(|t| t.access.clone()))
    }

    /// Ivideon refused `used`: the next call refreshes.
    pub fn forget_token(&self, used: &str) {
        let mut s = self.state.lock().expect("poisoned");
        if s.token.as_ref().is_some_and(|t| t.access == used) {
            s.token = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_login_round_trips_and_hides_its_token() {
        let login = Login {
            rt: "secret-refresh-1234".into(),
            owner: "100-owner".into(),
            api: "openapi-alpha-eu01.ivideon.com".into(),
            did: "d-1".into(),
        };
        let kept = login.encode();
        assert!(kept.starts_with("iv1.") && !kept.contains("secret-refresh"));
        assert_eq!(Login::decode_kept(&kept), Some(login.clone()));
        assert_eq!(Login::decode_kept("a typed password"), None);
        assert!(!format!("{login:?}").contains("secret"));
    }

    #[test]
    fn only_ivideons_hosts() {
        let ep = Endpoints::ivideon();
        assert_eq!(
            ep.api_base("openapi-alpha-eu01.ivideon.com").unwrap().as_str(),
            "https://openapi-alpha-eu01.ivideon.com/"
        );
        assert!(ep.api_base("api.example.com").is_none());
        assert!(ep.api_base("ivideon.com.example.com").is_none());
        assert!(ep.api_base("a/b.ivideon.com").is_none());
        assert!(ep.allows(&Url::parse("wss://streaming-1.ivideon.com/x").unwrap()));
        assert!(
            !ep.allows(&Url::parse("ws://streaming-1.ivideon.com/x").unwrap()),
            "never in the clear"
        );
        assert!(!ep.allows(&Url::parse("wss://evil.example/x").unwrap()));
        let fake = Endpoints::at(&Url::parse("http://127.0.0.1:20350/").unwrap());
        assert!(fake.allows(&Url::parse("ws://127.0.0.1:20350/ws/1").unwrap()));
        assert_eq!(fake.api_base("anything").unwrap().as_str(), "http://127.0.0.1:20350/");
    }

    #[test]
    fn the_token_answer_and_refusals() {
        let (login, token) = token_answer(
            &json!({"access_token": "a1", "refresh_token": "r1", "expires_in": 3600, "owner_id": 100, "api_host": "openapi-alpha-eu01.ivideon.com"}),
            "d",
            None,
        )
        .unwrap();
        assert_eq!(
            (login.owner.as_str(), login.rt.as_str(), token.access.as_str()),
            ("100", "r1", "a1")
        );
        // A refresh without a new refresh token keeps the old one.
        let (again, _) = token_answer(&json!({"access_token": "a2", "expires_in": 60}), "d", Some(&login)).unwrap();
        assert_eq!(
            (again.rt.as_str(), again.owner.as_str(), again.api.as_str()),
            ("r1", "100", login.api.as_str())
        );
        assert_eq!(refusal(&json!({"error": "invalid_grant"})), Error::Refused);
        assert_eq!(refusal(&json!({"error": "otp_required"})), Error::SecondStep);
        assert_eq!(refusal(&Value::Null), Error::Refused);
    }
}
