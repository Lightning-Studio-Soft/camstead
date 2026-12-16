//! Google's sign-in for the SDM API, with the owner's own Device Access
//! project and OAuth client (ADR 0064), as Home Assistant's Nest
//! integration has it.
//!
//! - The consent page is Google's Partner Connections Manager
//!   (`nestservices.google.com/partnerconnections/{project}/auth`): the
//!   owner picks the home and the devices to share, then Google sends the
//!   browser to the client's redirect URI with a one-time `code` and our
//!   `state`. The hub builds the page's address ([`consent_url`]); the
//!   app opens it in the phone's browser and hands back what the browser
//!   ended on ([`code_from`] reads the code out of a pasted address).
//! - The redirect is `https://www.google.com` (Google's own SDM quick
//!   start; a "Web application" client allows it, and it needs no server
//!   of ours): no out-of-band code, which Google ended in 2022.
//! - The code goes to Google's token endpoint with the client's id and
//!   secret, once; Google answers with an access token (an hour) and a
//!   refresh token. What the hub keeps is the [`Login`]: the refresh
//!   token, the client's id and secret and the Pub/Sub subscription, as
//!   each camera's password (sealed with the phone's key in Phone only).
//!   Neither the code nor a token is ever logged.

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
use tracing::{debug, info, warn};
use url::Url;

/// The maker's name in the hub's errors (`maker_consent_needed`, …).
pub const MAKER: &str = "Google Nest";
/// Where Google's consent sends the browser: Google's own SDM quick start
/// uses it, so it needs no server of ours.
pub const REDIRECT: &str = "https://www.google.com";
/// The SDM API, and Pub/Sub for the events (the subscription is the
/// owner's own, in their Cloud project).
pub const SCOPES: &str = "https://www.googleapis.com/auth/sdm.service https://www.googleapis.com/auth/pubsub";
/// Every call to Google: one that doesn't answer in this is the camera
/// offline (the app's "short offline state"), never a long wait.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(12);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);
/// An access token is refreshed this long before Google says it expires.
const EXPIRY_MARGIN: Duration = Duration::from_secs(60);
/// The kept login's form: `nest1.` and base64url of its JSON.
const KEPT: &str = "nest1.";

/// Where Google answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoints {
    /// The Partner Connections Manager's consent page, up to the project.
    pub consent: Url,
    /// The OAuth token endpoint.
    pub token: Url,
    /// The SDM API (`v1/`).
    pub sdm: Url,
    /// Cloud Pub/Sub (`v1/`).
    pub pubsub: Url,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self::google()
    }
}

impl Endpoints {
    /// Google's own.
    pub fn google() -> Self {
        let u = |s: &str| Url::parse(s).expect("a valid URL");
        Self {
            consent: u("https://nestservices.google.com/partnerconnections/"),
            token: u("https://www.googleapis.com/oauth2/v4/token"),
            sdm: u("https://smartdevicemanagement.googleapis.com/v1/"),
            pubsub: u("https://pubsub.googleapis.com/v1/"),
        }
    }

    /// Everything under one address (the fake cloud, QA):
    /// `/partnerconnections/`, `/token`, `/sdm/v1/`, `/pubsub/v1/`.
    pub fn at(base: &Url) -> Self {
        let join = |p: &str| base.join(p).expect("a path under the base");
        Self {
            consent: join("partnerconnections/"),
            token: join("token"),
            sdm: join("sdm/v1/"),
            pubsub: join("pubsub/v1/"),
        }
    }

    /// Whether these are Google's own (not a test's).
    pub fn is_google(&self) -> bool {
        *self == Self::google()
    }
}

/// The owner's OAuth client and where the events come from: what the add
/// form asks for, besides the project id (the camera's user name).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Client {
    /// The OAuth client's id (`….apps.googleusercontent.com`).
    #[serde(rename = "cid")]
    pub id: String,
    /// Its secret.
    #[serde(rename = "cs")]
    pub secret: String,
    /// The Pub/Sub subscription the events come on
    /// (`projects/{cloud project}/subscriptions/{name}`); none: no events.
    #[serde(rename = "sub", default, skip_serializing_if = "Option::is_none")]
    pub subscription: Option<String>,
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client")
            .field("id", &self.id)
            .field("subscription", &self.subscription)
            .finish_non_exhaustive()
    }
}

/// What the hub keeps for an account, as each of its cameras' password:
/// Google's refresh token and the client it was given to.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Login {
    /// The refresh token.
    pub rt: String,
    #[serde(flatten)]
    pub client: Client,
}

impl fmt::Debug for Login {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Login").field("client", &self.client).finish_non_exhaustive()
    }
}

impl Login {
    /// As stored: `nest1.` and base64url of `{"rt","cid","cs","sub"}`.
    pub fn encode(&self) -> String {
        format!("{KEPT}{}", B64.encode(serde_json::to_vec(self).expect("serializable")))
    }

    /// A login the hub kept (never a client secret typed in the add form):
    /// how a camera moved to another hub comes, and how a stored one reads.
    pub fn decode(raw: &str) -> Option<Self> {
        let bytes = B64.decode(raw.trim().strip_prefix(KEPT)?).ok()?;
        let login: Login = serde_json::from_slice(&bytes).ok()?;
        (!login.rt.is_empty() && !login.client.id.is_empty() && !login.client.secret.is_empty()).then_some(login)
    }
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
    /// The owner must allow the hub on Google's consent page.
    #[error("allow Camstead on Google's page")]
    ConsentNeeded(String),
    /// Google refused the code (used, expired, or for another client).
    #[error("Google refused that code")]
    WrongCode,
    /// Google refused the OAuth client (its id or secret).
    #[error("Google refused the OAuth client's id or secret")]
    BadClient,
    /// The refresh token isn't accepted any more (access removed in the
    /// Partner Connections Manager or the Google account, the client's
    /// secret changed, or a seven-day token of a project in testing).
    #[error("Google no longer accepts the hub's sign-in")]
    Revoked,
    #[error("Google's cloud didn't answer: {0}")]
    Offline(String),
    #[error("Google: {0}")]
    Other(String),
}

impl From<AuthError> for DriverError {
    fn from(e: AuthError) -> Self {
        match e {
            AuthError::ConsentNeeded(url) => DriverError::maker(MAKER, MakerCloudError::ConsentNeeded(url)),
            AuthError::WrongCode => DriverError::maker(MAKER, MakerCloudError::CodeWrong),
            AuthError::BadClient | AuthError::Revoked => DriverError::AuthFailed,
            AuthError::Offline(m) => DriverError::maker(MAKER, MakerCloudError::Unreachable(m)),
            AuthError::Other(m) => DriverError::Other(m),
        }
    }
}

/// An HTTP client for Google: short timeouts; Google's certificates are
/// checked with web PKI on the hub's roots (`camstead_core::tls`).
pub fn http_client() -> reqwest::Client {
    camstead_core::tls::http_client(|b| {
        b.timeout(REQUEST_TIMEOUT)
            .connect_timeout(CONNECT_TIMEOUT)
            .user_agent("camstead-hub")
    })
}

/// Google's consent page for `project` with `client_id`: the owner picks
/// the devices to share and allows the hub; Google then sends the browser
/// to [`REDIRECT`] with `code` and `state`.
pub fn consent_url(ep: &Endpoints, project: &str, client_id: &str, state: &str) -> String {
    let mut url = ep.consent.join(&format!("{project}/auth")).expect("a project path");
    url.query_pairs_mut()
        .append_pair("redirect_uri", REDIRECT)
        .append_pair("access_type", "offline")
        .append_pair("prompt", "consent")
        .append_pair("client_id", client_id)
        .append_pair("response_type", "code")
        .append_pair("scope", SCOPES)
        .append_pair("state", state);
    url.to_string()
}

/// The code out of what the owner pasted: the address Google's consent
/// ended on (`https://www.google.com/?state=…&code=…&scope=…`), or the
/// code alone. With an address, its `state` must be `state`.
pub fn code_from(pasted: &str, state: Option<&str>) -> Result<String, AuthError> {
    let pasted = pasted.trim();
    if pasted.is_empty() {
        return Err(AuthError::WrongCode);
    }
    let Ok(url) = Url::parse(pasted) else {
        // The code alone (`4/0A…`): no spaces, a plausible length.
        if pasted.len() >= 8 && pasted.len() <= 512 && !pasted.contains(char::is_whitespace) {
            return Ok(pasted.to_string());
        }
        return Err(AuthError::WrongCode);
    };
    let get = |k: &str| url.query_pairs().find(|(n, _)| n == k).map(|(_, v)| v.into_owned());
    if get("error").is_some() {
        // The owner chose Cancel, or Google refused: allow it again.
        return Err(AuthError::WrongCode);
    }
    if let (Some(want), Some(got)) = (state, get("state"))
        && want != got
    {
        return Err(AuthError::WrongCode);
    }
    get("code").filter(|c| !c.is_empty()).ok_or(AuthError::WrongCode)
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default)]
    expires_in: Option<u64>,
    #[serde(default)]
    refresh_token: Option<String>,
}

/// One grant at the token endpoint. `refreshing`: a refresh-token grant
/// (a refusal is a revoked token, not a wrong code).
async fn grant(
    http: &reqwest::Client,
    ep: &Endpoints,
    form: &[(&str, &str)],
    refreshing: bool,
) -> Result<(Option<String>, Token), AuthError> {
    let sent = http
        .post(ep.token.clone())
        .form(form)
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
        return Ok((t.refresh_token.filter(|r| !r.is_empty()), token));
    }
    let said: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    let error = said["error"].as_str().unwrap_or_default();
    match (status.as_u16(), error) {
        (_, "invalid_client" | "unauthorized_client") => Err(AuthError::BadClient),
        (_, "invalid_grant") if refreshing => Err(AuthError::Revoked),
        (_, "invalid_grant") => Err(AuthError::WrongCode),
        (400 | 401 | 403, _) if refreshing => Err(AuthError::Revoked),
        (400 | 401 | 403, _) => Err(AuthError::WrongCode),
        (s, _) if s >= 500 => Err(AuthError::Offline(format!("Google answered {s}"))),
        (s, _) => Err(AuthError::Other(format!("Google answered {s}"))),
    }
}

/// An error without its URL.
pub(crate) fn without_url(e: reqwest::Error) -> String {
    if e.is_timeout() {
        "no answer in time".into()
    } else if e.is_connect() {
        "no connection".into()
    } else {
        e.without_url().to_string()
    }
}

/// The code from Google's consent, for the client's tokens: the login to
/// keep and a first access token.
pub async fn exchange(http: &reqwest::Client, ep: &Endpoints, client: &Client, code: &str) -> Result<(Login, Token), AuthError> {
    let form = [
        ("grant_type", "authorization_code"),
        ("code", code),
        ("client_id", client.id.as_str()),
        ("client_secret", client.secret.as_str()),
        ("redirect_uri", REDIRECT),
    ];
    let (rt, token) = grant(http, ep, &form, false).await?;
    // Without `access_type=offline` Google gives no refresh token: the
    // consent page had it, so this would be another client's flow.
    let rt = rt.ok_or_else(|| AuthError::Other("Google gave no refresh token".into()))?;
    info!(client = %short(&client.id), "signed in to Google for Nest");
    Ok((
        Login {
            rt,
            client: client.clone(),
        },
        token,
    ))
}

/// A new access token for `login`. Google keeps the refresh token as it is
/// (it may send a new one; then that one is kept).
pub async fn refresh(http: &reqwest::Client, ep: &Endpoints, login: &Login) -> Result<(Login, Token), AuthError> {
    let form = [
        ("grant_type", "refresh_token"),
        ("refresh_token", login.rt.as_str()),
        ("client_id", login.client.id.as_str()),
        ("client_secret", login.client.secret.as_str()),
    ];
    let (rt, token) = grant(http, ep, &form, true).await?;
    Ok((
        Login {
            rt: rt.unwrap_or_else(|| login.rt.clone()),
            client: login.client.clone(),
        },
        token,
    ))
}

/// The client id's first digits (its project number): enough for a log.
pub fn short(client_id: &str) -> &str {
    let end = client_id.find('-').unwrap_or(client_id.len()).min(12);
    &client_id[..end]
}

/// An account's sign-in, shared by its cameras: the newest login, the
/// access token, and the refreshes in turn.
pub struct Account {
    http: reqwest::Client,
    ep: Endpoints,
    project: String,
    state: Mutex<State>,
    refreshing: tokio::sync::Mutex<()>,
    updates: broadcast::Sender<String>,
    /// The device list, shared by the account's cameras: Google allows a
    /// user five lists a minute per project.
    devices: Mutex<Option<(Instant, Vec<crate::api::Device>)>>,
    listing: tokio::sync::Mutex<()>,
}

struct State {
    login: Login,
    token: Option<Token>,
    /// Google refused the refresh token: nothing is tried again until the
    /// owner allows the hub again ([`Account::replace`]).
    revoked: bool,
}

impl fmt::Debug for Account {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Account").field("project", &self.project).finish_non_exhaustive()
    }
}

impl Account {
    pub fn new(http: reqwest::Client, ep: Endpoints, project: &str, login: Login, token: Option<Token>) -> Arc<Self> {
        Arc::new(Self {
            http,
            ep,
            project: project.to_string(),
            state: Mutex::new(State {
                login,
                token,
                revoked: false,
            }),
            refreshing: tokio::sync::Mutex::new(()),
            updates: broadcast::channel(8).0,
            devices: Mutex::new(None),
            listing: tokio::sync::Mutex::new(()),
        })
    }

    pub fn endpoints(&self) -> &Endpoints {
        &self.ep
    }

    pub fn http(&self) -> &reqwest::Client {
        &self.http
    }

    /// The Device Access project id.
    pub fn project(&self) -> &str {
        &self.project
    }

    /// The newest login (the stored form is [`Login::encode`]).
    pub fn login(&self) -> Login {
        self.state.lock().expect("poisoned").login.clone()
    }

    /// Each new login (encoded), for the hub to store.
    pub fn login_updates(&self) -> broadcast::Receiver<String> {
        self.updates.subscribe()
    }

    /// The device list read within `max_age`.
    pub fn cached_devices(&self, max_age: Duration) -> Option<Vec<crate::api::Device>> {
        let d = self.devices.lock().expect("poisoned");
        d.as_ref().filter(|(at, _)| at.elapsed() < max_age).map(|(_, v)| v.clone())
    }

    /// Keeps the device list just read.
    pub fn cache_devices(&self, list: Vec<crate::api::Device>) {
        *self.devices.lock().expect("poisoned") = Some((Instant::now(), list));
    }

    /// One device list read at a time.
    pub fn listing(&self) -> &tokio::sync::Mutex<()> {
        &self.listing
    }

    /// Google refused the refresh token.
    pub fn revoked(&self) -> bool {
        self.state.lock().expect("poisoned").revoked
    }

    /// A fresh consent replaces the account's login.
    pub fn replace(&self, login: Login, token: Token) {
        {
            let mut s = self.state.lock().expect("poisoned");
            s.login = login.clone();
            s.token = Some(token);
            s.revoked = false;
        }
        // The owner may have shared other devices this time.
        *self.devices.lock().expect("poisoned") = None;
        let _ = self.updates.send(login.encode());
    }

    /// The stored login changed under the account (another camera's
    /// restore brought a newer one): take it if this one was refused.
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
                    debug!(client = %short(&next.client.id), "Google sent a new refresh token");
                    let _ = self.updates.send(next.encode());
                }
                Ok(token.access)
            }
            Err(e @ (AuthError::Revoked | AuthError::BadClient)) => {
                warn!(client = %short(&login.client.id), "Google no longer accepts the hub's sign-in; allow Camstead again");
                self.state.lock().expect("poisoned").revoked = true;
                Err(e)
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

    /// A call to Google with the access token. A `401` refreshes the token
    /// and tries once more.
    pub async fn send(&self, method: reqwest::Method, url: Url, body: Option<&Value>) -> Result<reqwest::Response, ApiError> {
        self.send_timed(method, url, body, None).await
    }

    /// [`Self::send`], waiting `timeout` instead of [`REQUEST_TIMEOUT`] (a
    /// Pub/Sub pull, which waits for messages). A request that took that
    /// long is [`ApiError::TimedOut`].
    pub async fn send_timed(
        &self,
        method: reqwest::Method,
        url: Url,
        body: Option<&Value>,
        timeout: Option<Duration>,
    ) -> Result<reqwest::Response, ApiError> {
        for attempt in 0..2 {
            let access = self.access_token().await.map_err(ApiError::Auth)?;
            let mut req = self.http.request(method.clone(), url.clone()).bearer_auth(&access);
            if let Some(t) = timeout {
                req = req.timeout(t);
            }
            if let Some(v) = body {
                req = req.json(v);
            }
            let r = req.send().await.map_err(|e| {
                if e.is_timeout() {
                    ApiError::TimedOut
                } else {
                    ApiError::Offline(without_url(e))
                }
            })?;
            match r.status().as_u16() {
                401 if attempt == 0 => {
                    self.forget_token(&access);
                    continue;
                }
                401 => return Err(ApiError::Auth(AuthError::Revoked)),
                s @ (400 | 403 | 404 | 409 | 429) => {
                    let said: Value = r.json().await.unwrap_or(Value::Null);
                    let message = said["error"]["message"].as_str().unwrap_or_default().to_string();
                    return Err(match s {
                        404 => ApiError::NotFound,
                        429 => ApiError::RateLimited,
                        _ => ApiError::Refused(s, message),
                    });
                }
                s if s >= 500 => return Err(ApiError::Offline(format!("Google answered {s}"))),
                s if !(200..300).contains(&s) => return Err(ApiError::Refused(s, String::new())),
                _ => return Ok(r),
            }
        }
        Err(ApiError::Auth(AuthError::Revoked))
    }
}

/// A call to Google that failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ApiError {
    #[error(transparent)]
    Auth(AuthError),
    #[error("Google's cloud didn't answer: {0}")]
    Offline(String),
    /// No answer in the time the request was given.
    #[error("Google's cloud didn't answer in time")]
    TimedOut,
    #[error("Google doesn't have that")]
    NotFound,
    /// Google's per-minute limits (`RESOURCE_EXHAUSTED`).
    #[error("Google asks to slow down")]
    RateLimited,
    /// Google answered with this status and message (`FAILED_PRECONDITION`
    /// for a camera that's offline, `INVALID_ARGUMENT`, a device that
    /// doesn't have that command…).
    #[error("Google answered {0}: {1}")]
    Refused(u16, String),
    #[error("{0}")]
    Other(String),
}

impl From<ApiError> for DriverError {
    fn from(e: ApiError) -> Self {
        match e {
            ApiError::Auth(a) => a.into(),
            ApiError::Offline(m) => DriverError::maker(MAKER, MakerCloudError::Unreachable(m)),
            ApiError::TimedOut => DriverError::maker(MAKER, MakerCloudError::Unreachable("no answer in time".into())),
            ApiError::NotFound => DriverError::Offline("Google no longer shares this device".into()),
            ApiError::RateLimited => DriverError::Offline("Google asks to slow down; try again in a minute".into()),
            ApiError::Refused(_, m) if m.is_empty() => DriverError::Offline("Google refused the request".into()),
            ApiError::Refused(_, m) => DriverError::Offline(format!("Google: {m}")),
            ApiError::Other(m) => DriverError::Other(m),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client() -> Client {
        Client {
            id: "123456789012-abcdefghijklmnopqrstuvwxyz012345.apps.googleusercontent.com".into(),
            secret: "GOCSPX-not-a-real-secret-0000000".into(),
            subscription: Some("projects/my-cloud/subscriptions/camstead".into()),
        }
    }

    #[test]
    fn a_login_round_trips_and_hides_its_secrets() {
        let login = Login {
            rt: "1//0g-not-a-real-refresh-token".into(),
            client: client(),
        };
        let raw = login.encode();
        assert!(raw.starts_with("nest1.") && !raw.contains("not-a-real"));
        // Kept under the hub's longest password, with a real token's length.
        let long = Login {
            rt: format!("1//0g{}", "x".repeat(98)),
            client: client(),
        };
        assert!(long.encode().len() <= 512, "{}", long.encode().len());
        assert_eq!(Login::decode(&raw), Some(login.clone()));
        assert_eq!(
            Login::decode("GOCSPX-typed-in-the-form"),
            None,
            "a client secret isn't a kept login"
        );
        assert_eq!(Login::decode("nest1.!!"), None);
        let shown = format!("{login:?}");
        assert!(!shown.contains("refresh") && !shown.contains("GOCSPX"), "{shown}");
    }

    #[test]
    fn the_consent_page_and_the_code_back() {
        let ep = Endpoints::google();
        let url = consent_url(&ep, "a1b2c3d4-0000-4000-8000-000000000001", &client().id, "st4te");
        assert!(url.starts_with("https://nestservices.google.com/partnerconnections/a1b2c3d4-0000-4000-8000-000000000001/auth?"));
        let u = Url::parse(&url).unwrap();
        let q: std::collections::HashMap<_, _> = u.query_pairs().collect();
        assert_eq!(q["redirect_uri"], "https://www.google.com");
        assert_eq!((q["access_type"].as_ref(), q["prompt"].as_ref()), ("offline", "consent"));
        assert_eq!(q["response_type"], "code");
        assert!(q["scope"].contains("sdm.service") && q["scope"].contains("pubsub"));
        assert_eq!(q["state"], "st4te");

        let back = "https://www.google.com/?state=st4te&code=4/0AfakeCode-1&scope=https://www.googleapis.com/auth/sdm.service";
        assert_eq!(code_from(back, Some("st4te")).unwrap(), "4/0AfakeCode-1");
        assert_eq!(code_from(&format!("  {back}\n"), None).unwrap(), "4/0AfakeCode-1");
        assert_eq!(code_from(back, Some("other")), Err(AuthError::WrongCode), "another consent's state");
        assert_eq!(code_from("4/0AfakeCode-1", Some("st4te")).unwrap(), "4/0AfakeCode-1");
        assert_eq!(
            code_from("https://www.google.com/?error=access_denied&state=st4te", None),
            Err(AuthError::WrongCode)
        );
        assert_eq!(code_from("", None), Err(AuthError::WrongCode));
        assert_eq!(code_from("two words", None), Err(AuthError::WrongCode));
    }

    #[test]
    fn endpoints_under_one_address() {
        let ep = Endpoints::at(&Url::parse("http://127.0.0.1:19190/").unwrap());
        assert_eq!(ep.token.as_str(), "http://127.0.0.1:19190/token");
        assert_eq!(
            ep.sdm.join("enterprises/p/devices").unwrap().as_str(),
            "http://127.0.0.1:19190/sdm/v1/enterprises/p/devices"
        );
        assert!(Endpoints::google().is_google() && !ep.is_google());
    }

    #[test]
    fn errors_map_to_the_hubs() {
        assert_eq!(
            DriverError::from(AuthError::ConsentNeeded("https://x".into())),
            DriverError::maker("Google Nest", MakerCloudError::ConsentNeeded("https://x".into()))
        );
        assert_eq!(
            DriverError::from(AuthError::WrongCode),
            DriverError::maker("Google Nest", MakerCloudError::CodeWrong)
        );
        assert_eq!(DriverError::from(AuthError::Revoked), DriverError::AuthFailed);
        assert_eq!(DriverError::from(AuthError::BadClient), DriverError::AuthFailed);
        assert!(matches!(DriverError::from(ApiError::RateLimited), DriverError::Offline(_)));
    }
}
