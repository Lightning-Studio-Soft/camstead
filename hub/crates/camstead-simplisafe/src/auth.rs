//! SimpliSafe's sign-in and the account its cameras share.
//!
//! Ported from simplisafe-python's `util/auth.py` and `api.py` (MIT, see
//! NOTICE): SimpliSafe signs its apps in with Auth0 on
//! `auth.simplisafe.com`, OAuth 2.0's authorization code with PKCE, as its
//! iPhone app (the app's client id, its redirect
//! `com.simplisafe.mobile://…/callback`, its scopes):
//!
//! 1. the hub makes a PKCE verifier and a `state`, and names the sign-in
//!    page ([`authorize_url`]): `409 maker_consent_needed`;
//! 2. the owner signs in there, in a computer's browser (a phone hands the
//!    page's last address to SimpliSafe's app); the password and
//!    SimpliSafe's own code by text or email go to SimpliSafe's page only,
//!    never to the hub. The page ends on the app's redirect with a
//!    one-time `code`, which the browser can't open: the owner copies that
//!    address from the browser's console and pastes it back
//!    ([`code_from`]);
//! 3. the code and the verifier go to `/oauth/token` once
//!    ([`exchange`]): an access token (an hour) and a refresh token;
//! 4. `GET /v1/api/authCheck` names the user.
//!
//! What the hub keeps is the [`Login`]: SimpliSafe's refresh token and the
//! user id. A refresh may answer with a new refresh token (Auth0's
//! rotation); the newest goes out on [`Account::login_updates`].

use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD as B64, URL_SAFE_NO_PAD as B64URL};
use camstead_core::driver::{DriverError, MakerCloudError};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::broadcast;
use tokio::time::Instant;
use tracing::{debug, info, warn};
use url::Url;

/// The maker's name in the hub's errors.
pub const MAKER: &str = "SimpliSafe";
/// SimpliSafe's iPhone app's Auth0 client (simplisafe-python's).
const CLIENT_ID: &str = "42aBZ5lYrVW12jfOuu3CQROitwxg9sN5";
/// What Auth0's Swift SDK sends about itself (base64 JSON: Auth0.swift
/// 2.3.2 on iOS 16.3): with it, and `device`, Auth0 gives a refresh token
/// (simplisafe-python #487).
const AUTH0_CLIENT: &str = "eyJ2ZXJzaW9uIjoiMi4zLjIiLCJuYW1lIjoiQXV0aDAuc3dpZnQiLCJlbnYiOnsic3dpZnQiOiI1LngiLCJpT1MiOiIxNi4zIn19";
/// The hub's user agent: a product token of its own (SimpliSafe's gateway
/// refuses lowercase SDK tokens such as `okhttp/…`).
pub const USER_AGENT: &str = concat!("Camstead-Hub/", env!("CARGO_PKG_VERSION"));
/// Where SimpliSafe's page sends the browser: the app's own address, which
/// a browser can't open; the owner copies it.
pub const REDIRECT: &str = "com.simplisafe.mobile://auth.simplisafe.com/ios/com.simplisafe.mobile/callback";
const SCOPE: &str = "offline_access email openid https://api.simplisafe.com/scopes/user:platform";
const AUDIENCE: &str = "https://api.simplisafe.com/";
/// Every call to SimpliSafe's cloud.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(12);
/// A token is refreshed this long before SimpliSafe says it expires.
const EXPIRY_MARGIN: Duration = Duration::from_secs(60);
/// The kept login's form: `ss1.` and base64 of its JSON.
const KEPT: &str = "ss1.";

/// Where SimpliSafe's cloud answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoints {
    /// Auth0: `/authorize`, `/oauth/token`.
    pub auth: Url,
    /// The app API (`…/v1/`).
    pub api: Url,
    /// The media servers (`…/v1/`): live view as FLV.
    pub media: Url,
    /// The app hub (`…/v2/`): newer cameras' live view (Kinesis).
    pub app_hub: Url,
    /// The event socket.
    pub socket: Url,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self::simplisafe()
    }
}

impl Endpoints {
    /// SimpliSafe's own (simplisafe-python's constants).
    pub fn simplisafe() -> Self {
        let u = |s: &str| Url::parse(s).expect("a URL");
        Self {
            auth: u("https://auth.simplisafe.com/"),
            api: u("https://api.simplisafe.com/v1/"),
            media: u("https://media.simplisafe.com/v1/"),
            app_hub: u("https://app-hub.prd.aser.simplisafe.com/v2/"),
            socket: u("wss://socketlink.prd.aser.simplisafe.com/"),
        }
    }

    /// Everything under one address (the fake cloud, QA): `/authorize`,
    /// `/oauth/token`, `/v1/…`, `/media/v1/…`, `/app-hub/v2/…`, `/socket`.
    pub fn at(base: &Url) -> Self {
        let join = |p: &str| base.join(p).expect("a path under the base");
        let mut socket = join("socket");
        let _ = socket.set_scheme(if base.scheme() == "https" { "wss" } else { "ws" });
        Self {
            auth: base.clone(),
            api: join("v1/"),
            media: join("media/v1/"),
            app_hub: join("app-hub/v2/"),
            socket,
        }
    }

    pub fn is_simplisafe(&self) -> bool {
        *self == Self::simplisafe()
    }
}

/// What the hub keeps for an account, as each of its cameras' password:
/// SimpliSafe's refresh token and the user it belongs to.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Login {
    pub rt: String,
    /// SimpliSafe's user id (`authCheck`).
    pub uid: u64,
}

impl fmt::Debug for Login {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Login").field("uid", &self.uid).finish_non_exhaustive()
    }
}

impl Login {
    /// As stored: `ss1.` and base64 of `{"rt","uid"}`.
    pub fn encode(&self) -> String {
        format!("{KEPT}{}", B64.encode(serde_json::to_vec(self).expect("serializable")))
    }

    /// A login the hub kept, never something typed.
    pub fn decode_kept(raw: &str) -> Option<Self> {
        let rest = raw.trim().strip_prefix(KEPT)?;
        let login: Login = serde_json::from_slice(&B64.decode(rest).ok()?).ok()?;
        (!login.rt.is_empty() && login.uid != 0).then_some(login)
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
    /// The owner must sign in on SimpliSafe's page, at this address.
    #[error("sign in on SimpliSafe's page")]
    ConsentNeeded(String),
    /// SimpliSafe refused the code (used, expired, or another sign-in's).
    #[error("SimpliSafe refused that code")]
    WrongCode,
    /// SimpliSafe's page signed in to another account than the email given.
    #[error("SimpliSafe's page signed in to another account ({0})")]
    OtherAccount(String),
    /// The refresh token isn't accepted any more.
    #[error("SimpliSafe no longer accepts the hub's sign-in")]
    Revoked,
    #[error("SimpliSafe holds sign-ins back for a while")]
    RateLimited,
    #[error("SimpliSafe's cloud didn't answer: {0}")]
    Offline(String),
    #[error("SimpliSafe: {0}")]
    Other(String),
}

impl From<AuthError> for DriverError {
    fn from(e: AuthError) -> Self {
        match e {
            AuthError::ConsentNeeded(url) => DriverError::maker(MAKER, MakerCloudError::ConsentNeeded(url)),
            AuthError::WrongCode => DriverError::maker(MAKER, MakerCloudError::CodeWrong),
            AuthError::OtherAccount(masked) => DriverError::InvalidSetting(format!(
                "SimpliSafe's page signed in to {masked}, not the email given: sign in with that account"
            )),
            AuthError::Revoked => DriverError::AuthFailed,
            AuthError::RateLimited => DriverError::LockedOut(Some(600)),
            AuthError::Offline(m) => DriverError::maker(MAKER, MakerCloudError::Unreachable(m)),
            AuthError::Other(m) => DriverError::Other(m),
        }
    }
}

/// An HTTP client for SimpliSafe's cloud: short timeouts, no redirects
/// followed, no cookies kept (SimpliSafe's load balancer refuses stale
/// ones), web PKI (`camstead_core::tls`'s roots), the hub's user agent.
pub fn http_client() -> reqwest::Client {
    camstead_core::tls::http_client(|b| {
        b.timeout(REQUEST_TIMEOUT)
            .connect_timeout(Duration::from_secs(5))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(USER_AGENT)
    })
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

/// A sign-in the hub named a page for: what the code must come back with.
#[derive(Clone)]
pub struct Pending {
    pub verifier: String,
    pub state: String,
    /// The device id SimpliSafe's page is told (a UUID, upper case).
    pub device: String,
}

impl fmt::Debug for Pending {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pending").finish_non_exhaustive()
    }
}

impl Pending {
    /// A new PKCE verifier (43 characters, as RFC 7636 asks) and `state`.
    pub fn new() -> Self {
        Self {
            verifier: B64URL.encode(rand::random::<[u8; 32]>()),
            state: hex::encode(rand::random::<[u8; 12]>()),
            device: uuid_upper(rand::random()),
        }
    }

    /// The verifier's S256 challenge.
    pub fn challenge(&self) -> String {
        B64URL.encode(Sha256::digest(self.verifier.as_bytes()))
    }
}

/// A random version-4 UUID, upper case (as iOS writes a device id).
fn uuid_upper(b: [u8; 16]) -> String {
    let mut b = b;
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h = hex::encode_upper(b);
    format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}

impl Default for Pending {
    fn default() -> Self {
        Self::new()
    }
}

/// SimpliSafe's sign-in page for `pending`, with the account's email as a
/// hint (the page fills it in).
pub fn authorize_url(ep: &Endpoints, pending: &Pending, email: &str) -> String {
    let mut url = ep.auth.join("authorize").expect("a path");
    url.query_pairs_mut()
        .append_pair("audience", AUDIENCE)
        .append_pair("auth0Client", AUTH0_CLIENT)
        .append_pair("client_id", CLIENT_ID)
        .append_pair("code_challenge", &pending.challenge())
        .append_pair("code_challenge_method", "S256")
        .append_pair("device", "iPhone")
        .append_pair("device_id", &pending.device)
        .append_pair("redirect_uri", REDIRECT)
        .append_pair("response_type", "code")
        .append_pair("scope", SCOPE)
        .append_pair("state", &pending.state)
        .append_pair("login_hint", email.trim());
    url.to_string()
}

/// The code out of what the owner pasted: the address SimpliSafe's page
/// ended on (`com.simplisafe.mobile://…/callback?code=…&state=…`), or the
/// code alone. With an address and a `state`, it must be `state`.
pub fn code_from(pasted: &str, state: Option<&str>) -> Result<String, AuthError> {
    // Home Assistant's form strips a leading `=` copied with the code.
    let pasted = pasted.trim().trim_start_matches('=');
    if pasted.is_empty() || pasted.len() > 2048 {
        return Err(AuthError::WrongCode);
    }
    let Ok(url) = Url::parse(pasted) else {
        // The code alone: Auth0's codes are URL-safe text, no spaces.
        let plausible = (8..=512).contains(&pasted.len())
            && pasted
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~'));
        return if plausible {
            Ok(pasted.to_string())
        } else {
            Err(AuthError::WrongCode)
        };
    };
    let get = |k: &str| url.query_pairs().find(|(n, _)| n == k).map(|(_, v)| v.into_owned());
    if get("error").is_some() {
        return Err(AuthError::WrongCode);
    }
    if let (Some(want), Some(got)) = (state, get("state"))
        && want != got
    {
        return Err(AuthError::WrongCode);
    }
    get("code").filter(|c| !c.is_empty()).ok_or(AuthError::WrongCode)
}

/// The email in an OpenID id token (its payload, unverified: it came from
/// SimpliSafe's token endpoint over TLS, in answer to our code). Only used
/// to check the page signed in to the account the owner named.
pub fn id_token_email(id_token: &str) -> Option<String> {
    let payload = id_token.split('.').nth(1)?;
    let bytes = B64URL.decode(payload.trim_end_matches('=')).ok()?;
    let v: Value = serde_json::from_slice(&bytes).ok()?;
    v["email"].as_str().map(|e| e.trim().to_lowercase())
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default)]
    expires_in: Option<u64>,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    id_token: Option<String>,
}

/// One grant at the token endpoint; `refreshing`: a refusal is a revoked
/// token, not a wrong code.
async fn grant(http: &reqwest::Client, ep: &Endpoints, body: Value, refreshing: bool) -> Result<(TokenResponse, Token), AuthError> {
    let r = http
        .post(ep.auth.join("oauth/token").expect("a path"))
        .header("content-type", "application/json")
        // "SS seems to need these" (homebridge-simplisafe3, on refreshes).
        .header("auth0-client", AUTH0_CLIENT)
        .json(&body)
        .send()
        .await
        .map_err(|e| AuthError::Offline(without_url(e)))?;
    let status = r.status();
    let text = r.text().await.map_err(|e| AuthError::Offline(without_url(e)))?;
    if status.is_success() {
        let t: TokenResponse = serde_json::from_str(&text).map_err(|_| AuthError::Other("an answer without a token".into()))?;
        let lifetime = Duration::from_secs(t.expires_in.unwrap_or(3600).max(120));
        let token = Token {
            access: t.access_token.clone(),
            refresh_at: Instant::now() + lifetime - EXPIRY_MARGIN,
        };
        return Ok((t, token));
    }
    let said: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    match (status.as_u16(), said["error"].as_str().unwrap_or_default()) {
        (429, _) => Err(AuthError::RateLimited),
        (_, "invalid_grant") if refreshing => Err(AuthError::Revoked),
        (_, "invalid_grant") => Err(AuthError::WrongCode),
        (400 | 401 | 403, _) if refreshing => Err(AuthError::Revoked),
        (400 | 401 | 403, _) => Err(AuthError::WrongCode),
        (s, _) if s >= 500 => Err(AuthError::Offline(format!("SimpliSafe answered {s}"))),
        (s, _) => Err(AuthError::Other(format!("SimpliSafe answered {s}"))),
    }
}

/// The code from SimpliSafe's page and the sign-in's verifier, for the
/// account's tokens: the refresh token, a first access token, and the
/// email the page signed in with (when the id token says it).
pub async fn exchange(
    http: &reqwest::Client,
    ep: &Endpoints,
    code: &str,
    pending: &Pending,
) -> Result<(String, Token, Option<String>), AuthError> {
    let body = json!({
        "grant_type": "authorization_code",
        "client_id": CLIENT_ID,
        "code_verifier": pending.verifier,
        "code": code,
        "redirect_uri": REDIRECT,
    });
    let (t, token) = grant(http, ep, body, false).await?;
    // `offline_access` asks for one; without it the hub couldn't stay signed in.
    let rt = t
        .refresh_token
        .filter(|r| !r.is_empty())
        .ok_or_else(|| AuthError::Other("SimpliSafe gave no refresh token".into()))?;
    let email = t.id_token.as_deref().and_then(id_token_email);
    Ok((rt, token, email))
}

/// A new access token for `login`; a new refresh token when SimpliSafe
/// turns it over, else the same.
pub async fn refresh(http: &reqwest::Client, ep: &Endpoints, login: &Login) -> Result<(Login, Token), AuthError> {
    let body = json!({
        "grant_type": "refresh_token",
        "client_id": CLIENT_ID,
        "refresh_token": login.rt,
    });
    let (t, token) = grant(http, ep, body, true).await?;
    Ok((
        Login {
            rt: t.refresh_token.filter(|r| !r.is_empty()).unwrap_or_else(|| login.rt.clone()),
            uid: login.uid,
        },
        token,
    ))
}

/// The user an access token belongs to (`authCheck`).
pub async fn user_id(http: &reqwest::Client, ep: &Endpoints, access: &str) -> Result<u64, AuthError> {
    let r = http
        .get(ep.api.join("api/authCheck").expect("a path"))
        .bearer_auth(access)
        .send()
        .await
        .map_err(|e| AuthError::Offline(without_url(e)))?;
    match r.status().as_u16() {
        401 | 403 => return Err(AuthError::Revoked),
        429 => return Err(AuthError::RateLimited),
        s if s >= 500 => return Err(AuthError::Offline(format!("SimpliSafe answered {s}"))),
        s if !(200..300).contains(&s) => return Err(AuthError::Other(format!("SimpliSafe answered {s}"))),
        _ => {}
    }
    let v: Value = r
        .json()
        .await
        .map_err(|_| AuthError::Other("SimpliSafe's user didn't read".into()))?;
    v["userId"]
        .as_u64()
        .filter(|u| *u != 0)
        .ok_or_else(|| AuthError::Other("SimpliSafe gave no user".into()))
}

/// A call to SimpliSafe's API that failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ApiError {
    #[error(transparent)]
    Auth(AuthError),
    #[error("SimpliSafe's cloud didn't answer: {0}")]
    Offline(String),
    /// `429`: SimpliSafe asks the hub to slow down.
    #[error("SimpliSafe asked the hub to slow down")]
    Slow,
    #[error("SimpliSafe doesn't have that")]
    NotFound,
    /// `402`/`403` on a camera: no plan that covers it.
    #[error("SimpliSafe refused it for this camera's plan")]
    NoPlan,
    #[error("SimpliSafe answered {0}")]
    Status(u16),
    #[error("{0}")]
    Other(String),
}

impl From<ApiError> for DriverError {
    fn from(e: ApiError) -> Self {
        match e {
            ApiError::Auth(a) => a.into(),
            ApiError::Offline(m) => DriverError::maker(MAKER, MakerCloudError::Unreachable(m)),
            ApiError::Slow => DriverError::Offline("SimpliSafe asked the hub to slow down; it tries again soon".into()),
            ApiError::NotFound => DriverError::Offline("SimpliSafe no longer has this camera".into()),
            ApiError::NoPlan => DriverError::Unsupported("live view needs a SimpliSafe plan for this camera".into()),
            ApiError::Status(s) => DriverError::Other(format!("SimpliSafe answered {s}")),
            ApiError::Other(m) => DriverError::Other(m),
        }
    }
}

/// An account's sign-in, shared by its cameras.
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
    /// SimpliSafe refused the refresh token: nothing is tried again until
    /// a fresh sign-in ([`Account::replace`]).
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

    pub fn login(&self) -> Login {
        self.state.lock().expect("poisoned").login.clone()
    }

    pub fn user_id(&self) -> u64 {
        self.state.lock().expect("poisoned").login.uid
    }

    pub fn login_updates(&self) -> broadcast::Receiver<String> {
        self.updates.subscribe()
    }

    pub fn revoked(&self) -> bool {
        self.state.lock().expect("poisoned").revoked
    }

    /// A fresh sign-in replaces the account's login.
    pub fn replace(&self, login: Login, token: Token) {
        {
            let mut s = self.state.lock().expect("poisoned");
            s.login = login.clone();
            s.token = Some(token);
            s.revoked = false;
        }
        let _ = self.updates.send(login.encode());
    }

    /// The stored login changed under the account: taken when it gave up.
    pub fn offer(&self, login: Login) {
        let mut s = self.state.lock().expect("poisoned");
        if s.login != login && s.revoked {
            s.login = login;
            s.token = None;
            s.revoked = false;
        }
    }

    fn valid_token(&self) -> Result<Option<String>, AuthError> {
        let s = self.state.lock().expect("poisoned");
        if s.revoked {
            return Err(AuthError::Revoked);
        }
        Ok(s.token.as_ref().filter(|t| Instant::now() < t.refresh_at).map(|t| t.access.clone()))
    }

    /// An access token that was refused: the next call refreshes.
    pub fn forget(&self, used: &str) {
        let mut s = self.state.lock().expect("poisoned");
        if s.token.as_ref().is_some_and(|t| t.access == used) {
            s.token = None;
        }
    }

    /// An access token, refreshed when it's about to expire (one refresh
    /// at a time for every camera of the account).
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
                    debug!(user = next.uid, "SimpliSafe turned the refresh token over");
                    let _ = self.updates.send(next.encode());
                }
                Ok(token.access)
            }
            Err(AuthError::Revoked) => {
                warn!(
                    user = login.uid,
                    "SimpliSafe no longer accepts the hub's sign-in; sign in to SimpliSafe again"
                );
                self.state.lock().expect("poisoned").revoked = true;
                Err(AuthError::Revoked)
            }
            Err(e) => Err(e),
        }
    }

    /// A call to `url` (SimpliSafe's API or app hub). A `401` refreshes the
    /// token and tries once more.
    pub async fn send(&self, method: reqwest::Method, url: Url, body: Option<&Value>) -> Result<reqwest::Response, ApiError> {
        for attempt in 0..2 {
            let access = self.access_token().await.map_err(ApiError::Auth)?;
            let mut req = self.http.request(method.clone(), url.clone()).bearer_auth(&access);
            if let Some(b) = body {
                req = req.json(b);
            }
            let r = req.send().await.map_err(|e| ApiError::Offline(without_url(e)))?;
            match r.status().as_u16() {
                401 if attempt == 0 => {
                    self.forget(&access);
                    continue;
                }
                401 => return Err(ApiError::Auth(AuthError::Revoked)),
                402 => return Err(ApiError::NoPlan),
                // SimpliSafe's gateway: blocked or held back for now (a
                // stale load-balancer cookie, which the hub never keeps).
                403 => return Err(ApiError::Slow),
                404 => return Err(ApiError::NotFound),
                429 => return Err(ApiError::Slow),
                s if s >= 500 => return Err(ApiError::Offline(format!("SimpliSafe answered {s}"))),
                s if !(200..300).contains(&s) => return Err(ApiError::Status(s)),
                _ => return Ok(r),
            }
        }
        Err(ApiError::Auth(AuthError::Revoked))
    }

    pub async fn json(&self, method: reqwest::Method, url: Url, body: Option<&Value>) -> Result<Value, ApiError> {
        let r = self.send(method, url, body).await?;
        r.json()
            .await
            .map_err(|e| ApiError::Other(format!("SimpliSafe's answer didn't read: {}", without_url(e))))
    }

    /// `path` under the app API.
    pub fn api(&self, path: &str) -> Result<Url, ApiError> {
        self.ep.api.join(path).map_err(|_| ApiError::Other("a bad path".into()))
    }
}

/// Signs in with the code from SimpliSafe's page: the login to keep and a
/// first access token. `email` is what the owner typed: the page must
/// have signed in to it when the id token names one.
pub async fn sign_in(
    http: &reqwest::Client,
    ep: &Endpoints,
    pasted: &str,
    pending: &Pending,
    email: &str,
) -> Result<(Login, Token), AuthError> {
    let code = code_from(pasted, Some(&pending.state))?;
    let (rt, token, signed_in_as) = exchange(http, ep, &code, pending).await?;
    if let Some(e) = signed_in_as
        && e != email.trim().to_lowercase()
    {
        return Err(AuthError::OtherAccount(camstead_cloudkeys::policy::mask(&e)));
    }
    let uid = user_id(http, ep, &token.access).await?;
    info!(user = uid, "signed in to SimpliSafe");
    Ok((Login { rt, uid }, token))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_login_round_trips_and_hides_its_token() {
        let login = Login {
            rt: "rt-secret".into(),
            uid: 1234,
        };
        let raw = login.encode();
        assert!(raw.starts_with("ss1.") && !raw.contains("rt-secret"));
        assert_eq!(Login::decode_kept(&raw), Some(login.clone()));
        assert_eq!(Login::decode_kept("a password"), None);
        assert!(!format!("{login:?}").contains("rt-secret"));
    }

    #[test]
    fn the_sign_in_page_and_the_code_back() {
        let ep = Endpoints::simplisafe();
        let p = Pending::new();
        assert_eq!(p.verifier.len(), 43);
        let url = Url::parse(&authorize_url(&ep, &p, " owner@example.com ")).unwrap();
        assert_eq!(url.host_str(), Some("auth.simplisafe.com"));
        assert_eq!(url.path(), "/authorize");
        let q: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(q["code_challenge"], p.challenge());
        assert_eq!(q["code_challenge_method"], "S256");
        assert_eq!(q["redirect_uri"], REDIRECT);
        assert_eq!(q["state"], p.state);
        assert_eq!(q["login_hint"], "owner@example.com");
        assert_eq!(q["device"], "iPhone");
        assert!(q["device_id"].len() == 36 && q["device_id"] == q["device_id"].to_uppercase());
        assert!(q["scope"].contains("offline_access"));
        let back = format!("{REDIRECT}?code=abcDEF123-_x&state={}", p.state);
        assert_eq!(code_from(&back, Some(&p.state)).unwrap(), "abcDEF123-_x");
        assert_eq!(code_from(&back, Some("another")), Err(AuthError::WrongCode), "another sign-in's");
        assert_eq!(code_from("abcDEF123-_x", Some(&p.state)).unwrap(), "abcDEF123-_x", "the code alone");
        assert_eq!(
            code_from("=abcDEF123-_x", None).unwrap(),
            "abcDEF123-_x",
            "as Home Assistant's form copies it"
        );
        assert_eq!(code_from("not a code", None), Err(AuthError::WrongCode));
        assert_eq!(
            code_from(&format!("{REDIRECT}?error=access_denied&state={}", p.state), Some(&p.state)),
            Err(AuthError::WrongCode)
        );
    }

    #[test]
    fn the_id_tokens_email() {
        let payload = B64URL.encode(br#"{"email":"Owner@Example.com","sub":"auth0|1"}"#);
        assert_eq!(id_token_email(&format!("e30.{payload}.sig")).as_deref(), Some("owner@example.com"));
        assert_eq!(id_token_email("not-a-jwt"), None);
    }

    #[test]
    fn errors_map_to_the_hubs() {
        assert_eq!(DriverError::from(AuthError::Revoked), DriverError::AuthFailed);
        assert_eq!(
            DriverError::from(AuthError::ConsentNeeded("https://x".into())),
            DriverError::maker("SimpliSafe", MakerCloudError::ConsentNeeded("https://x".into()))
        );
        assert!(matches!(DriverError::from(ApiError::NoPlan), DriverError::Unsupported(_)));
    }

    #[test]
    fn endpoints_under_one_address() {
        let at = Endpoints::at(&Url::parse("http://127.0.0.1:19400/").unwrap());
        assert_eq!(at.api.as_str(), "http://127.0.0.1:19400/v1/");
        assert_eq!(at.socket.as_str(), "ws://127.0.0.1:19400/socket");
        assert_eq!(at.media.as_str(), "http://127.0.0.1:19400/media/v1/");
        assert!(Endpoints::simplisafe().is_simplisafe());
    }
}
