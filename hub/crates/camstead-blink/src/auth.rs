//! Blink's sign-in and the account its cameras share.
//!
//! Ported from blinkpy's `auth.py` and `api.py` (MIT, see NOTICE): OAuth
//! 2.0 with PKCE on `api.oauth.blink.com`, as Blink's iPhone app signs in
//! (since 2025-11):
//!
//! 1. `GET /oauth/v2/authorize` with the PKCE challenge and the hub's
//!    `hardware_id` (a UUID: anything else gets `406`), keeping its cookies;
//! 2. `GET /oauth/v2/signin`: the page's `oauth-args` JSON has the CSRF
//!    token;
//! 3. `POST /oauth/v2/signin` with the email, password and token: a
//!    redirect is signed in; `412`, or `202` with `tsv_state`, means Blink
//!    sent its PIN (by text or email);
//! 4. `POST /oauth/v2/2fa/verify` with the PIN (`201 auth-completed`);
//! 5. `GET /oauth/v2/authorize` again: the redirect carries the `code`;
//! 6. `POST /oauth/token` (`authorization_code` with the verifier): the
//!    access and refresh tokens;
//! 7. `GET rest-prod…/api/v1/users/tier_info`: the account id and its
//!    region's host, `rest-{tier}.immedia-semi.com`.
//!
//! The password goes to Blink's sign-in once and is never kept. What the
//! hub keeps is the [`Login`]: Blink's refresh token and the hub's
//! hardware id. Blink answers every refresh with a new refresh token; the
//! newest goes out on [`Account::login_updates`].

use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD as B64, URL_SAFE_NO_PAD as B64URL};
use camstead_core::driver::{DriverError, MakerCloudError};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::sync::broadcast;
use tokio::time::Instant;
use tracing::{debug, info, warn};
use url::Url;

/// The maker's name in the hub's errors.
pub const MAKER: &str = "Blink";
/// What Blink's sign-in pages expect (blinkpy's, Blink's iPhone app's).
const OAUTH_UA: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.1 Mobile/15E148 Safari/604.1";
const TOKEN_UA: &str = "Blink/2511191620 CFNetwork/3860.200.71 Darwin/25.1.0";
const CLIENT_ID: &str = "ios";
const REDIRECT_URI: &str = "immedia-blink://applinks.blink.com/signin/callback";
const SCOPE: &str = "client";
/// Every call to Blink's cloud.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(12);
/// A token is refreshed this long before Blink says it expires.
const EXPIRY_MARGIN: Duration = Duration::from_secs(60);

/// Where Blink's cloud answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoints {
    /// The sign-in (`/oauth/v2/…`, `/oauth/token`).
    pub oauth: Url,
    /// `rest-prod`, which answers the tier.
    pub rest_prod: Url,
    /// Every region at `rest_prod` (the fake): no `rest-{tier}` host.
    pub one_host: bool,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self::blink()
    }
}

impl Endpoints {
    /// Blink's own (blinkpy's `constants.py`).
    pub fn blink() -> Self {
        Self {
            oauth: Url::parse("https://api.oauth.blink.com/").expect("a URL"),
            rest_prod: Url::parse("https://rest-prod.immedia-semi.com/").expect("a URL"),
            one_host: false,
        }
    }

    /// Everything under one address (the fake cloud, QA).
    pub fn at(base: &Url) -> Self {
        Self {
            oauth: base.clone(),
            rest_prod: base.clone(),
            one_host: true,
        }
    }

    pub fn is_blink(&self) -> bool {
        *self == Self::blink()
    }

    /// The region's API host for `tier` (`u011`, `e002`…; only letters and
    /// digits, so nothing else can be named).
    pub fn rest(&self, tier: &str) -> Option<Url> {
        if self.one_host {
            return Some(self.rest_prod.clone());
        }
        let ok = !tier.is_empty() && tier.len() <= 12 && tier.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
        ok.then(|| Url::parse(&format!("https://rest-{tier}.immedia-semi.com/")).ok())
            .flatten()
    }
}

/// What the hub keeps for an account, as each of its cameras' password:
/// Blink's refresh token and the hardware id Blink knows the hub by.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Login {
    pub rt: String,
    pub hid: String,
}

impl fmt::Debug for Login {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Login").field("hid", &self.hid).finish_non_exhaustive()
    }
}

const KEPT_PREFIX: &str = "blink1.";

impl Login {
    /// As stored: `blink1.` and base64 of `{"rt","hid"}`.
    pub fn encode(&self) -> String {
        format!("{KEPT_PREFIX}{}", B64.encode(serde_json::to_vec(self).expect("serializable")))
    }

    /// A login the hub kept, never a typed password.
    pub fn decode_kept(raw: &str) -> Option<Self> {
        let rest = raw.trim().strip_prefix(KEPT_PREFIX)?;
        let login: Login = serde_json::from_slice(&B64.decode(rest).ok()?).ok()?;
        (!login.rt.is_empty() && !login.hid.is_empty()).then_some(login)
    }
}

/// A hardware id for a first sign-in: a UUID (Blink refuses anything else).
pub fn new_hardware_id() -> String {
    uuid::Uuid::new_v4().to_string().to_uppercase()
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
    /// Blink sent its PIN: where to, as the app shows it.
    #[error("Blink sent a PIN to {0}")]
    NeedsCode(String),
    #[error("Blink refused that PIN")]
    WrongCode,
    #[error("Blink refused the email or password")]
    Refused,
    /// The refresh token isn't accepted any more.
    #[error("Blink no longer accepts the hub's sign-in")]
    Revoked,
    #[error("Blink holds sign-ins back for a while")]
    RateLimited,
    #[error("Blink's cloud didn't answer: {0}")]
    Offline(String),
    #[error("Blink: {0}")]
    Other(String),
}

impl From<AuthError> for DriverError {
    fn from(e: AuthError) -> Self {
        match e {
            AuthError::NeedsCode(to) => DriverError::maker(MAKER, MakerCloudError::CodeNeeded(to)),
            AuthError::WrongCode => DriverError::maker(MAKER, MakerCloudError::CodeWrong),
            AuthError::Refused | AuthError::Revoked => DriverError::AuthFailed,
            AuthError::RateLimited => DriverError::LockedOut(Some(600)),
            AuthError::Offline(m) => DriverError::maker(MAKER, MakerCloudError::Unreachable(m)),
            AuthError::Other(m) => DriverError::Other(m),
        }
    }
}

/// An HTTP client for Blink's cloud: short timeouts, no redirects followed
/// (the sign-in reads each one).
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

/// The sign-in's cookies, as the pages set them.
#[derive(Clone, Default)]
struct Jar(Vec<(String, String)>);

impl Jar {
    fn take(&mut self, headers: &reqwest::header::HeaderMap) {
        for v in headers.get_all(reqwest::header::SET_COOKIE).iter().filter_map(|v| v.to_str().ok()) {
            let Some((name, value)) = v.split(';').next().and_then(|c| c.trim().split_once('=')) else {
                continue;
            };
            self.0.retain(|(n, _)| n != name);
            self.0.push((name.to_string(), value.to_string()));
        }
    }

    fn header(&self) -> String {
        self.0.iter().map(|(n, v)| format!("{n}={v}")).collect::<Vec<_>>().join("; ")
    }
}

/// A PIN Blink sent, waiting for the owner: what verifying it needs.
#[derive(Clone)]
pub struct Pending {
    jar: Jar,
    csrf: String,
    verifier: String,
    hid: String,
    pub sent_to: String,
}

impl fmt::Debug for Pending {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pending").field("sent_to", &self.sent_to).finish_non_exhaustive()
    }
}

/// PKCE's verifier and its S256 challenge.
fn pkce() -> (String, String) {
    let verifier = B64URL.encode(rand::random::<[u8; 32]>());
    let challenge = B64URL.encode(Sha256::digest(verifier.as_bytes()));
    (verifier, challenge)
}

/// The CSRF token in the sign-in page's `oauth-args` JSON.
pub fn csrf_of(html: &str) -> Option<String> {
    let at = html.find("id=\"oauth-args\"")?;
    let open = at + html[at..].find('>')? + 1;
    let close = open + html[open..].find("</script>")?;
    let v: Value = serde_json::from_str(html[open..close].trim()).ok()?;
    v["csrf-token"].as_str().map(str::to_string)
}

fn form(pairs: &[(&str, &str)]) -> String {
    url::form_urlencoded::Serializer::new(String::new()).extend_pairs(pairs).finish()
}

fn page(http: &reqwest::Client, url: Url, jar: &Jar) -> reqwest::RequestBuilder {
    http.get(url)
        .header("user-agent", OAUTH_UA)
        .header("accept", "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8")
        .header("accept-language", "en-US,en;q=0.9")
        .header("cookie", jar.header())
}

fn offline(e: reqwest::Error) -> AuthError {
    AuthError::Offline(without_url(e))
}

fn status_error(status: reqwest::StatusCode) -> AuthError {
    match status.as_u16() {
        429 => AuthError::RateLimited,
        s if s >= 500 => AuthError::Offline(format!("Blink answered {s}")),
        s => AuthError::Other(format!("Blink answered {s}")),
    }
}

/// Signs in with the account's email and password, and the PIN Blink sent
/// after [`AuthError::NeedsCode`] (with the `pending` that left).
pub async fn sign_in(
    http: &reqwest::Client,
    ep: &Endpoints,
    email: &str,
    password: &str,
    hid: &str,
    code: Option<&str>,
    pending: &mut Option<Pending>,
) -> Result<(Login, Token), AuthError> {
    let code = code.map(str::trim).filter(|c| !c.is_empty());
    let mut p = match (code, pending.take()) {
        (Some(code), Some(mut p)) => {
            let verify = ep.oauth.join("oauth/v2/2fa/verify").expect("a path");
            let r = http
                .post(verify)
                .header("user-agent", OAUTH_UA)
                .header("content-type", "application/x-www-form-urlencoded")
                .header("origin", ep.oauth.as_str().trim_end_matches('/'))
                .header("referer", ep.oauth.join("oauth/v2/signin").expect("a path").as_str())
                .header("cookie", p.jar.header())
                .body(form(&[("2fa_code", code), ("csrf-token", &p.csrf), ("remember_me", "false")]))
                .send()
                .await
                .map_err(offline)?;
            p.jar.take(r.headers());
            let status = r.status();
            let done = status.as_u16() == 201
                && r.json::<Value>()
                    .await
                    .ok()
                    .and_then(|v| v["status"].as_str().map(str::to_string))
                    .as_deref()
                    == Some("auth-completed");
            if !done {
                if status.is_server_error() || status.as_u16() == 429 {
                    *pending = Some(p);
                    return Err(status_error(status));
                }
                *pending = Some(p);
                return Err(AuthError::WrongCode);
            }
            p
        }
        _ => {
            let (verifier, challenge) = pkce();
            let mut jar = Jar::default();
            let mut authorize = ep.oauth.join("oauth/v2/authorize").expect("a path");
            authorize.query_pairs_mut().extend_pairs([
                ("app_brand", "blink"),
                ("app_version", "50.1"),
                ("client_id", CLIENT_ID),
                ("code_challenge", challenge.as_str()),
                ("code_challenge_method", "S256"),
                ("device_brand", "Apple"),
                ("device_model", "iPhone16,1"),
                ("device_os_version", "26.1"),
                ("hardware_id", hid),
                ("redirect_uri", REDIRECT_URI),
                ("response_type", "code"),
                ("scope", SCOPE),
            ]);
            let r = page(http, authorize, &jar).send().await.map_err(offline)?;
            jar.take(r.headers());
            if r.status().as_u16() != 200 {
                return Err(status_error(r.status()));
            }
            let signin = ep.oauth.join("oauth/v2/signin").expect("a path");
            let r = page(http, signin.clone(), &jar).send().await.map_err(offline)?;
            jar.take(r.headers());
            if r.status().as_u16() != 200 {
                return Err(status_error(r.status()));
            }
            let html = r.text().await.map_err(offline)?;
            let csrf = csrf_of(&html).ok_or_else(|| AuthError::Other("Blink's sign-in page changed".into()))?;
            let r = http
                .post(signin.clone())
                .header("user-agent", OAUTH_UA)
                .header("accept", "*/*")
                .header("content-type", "application/x-www-form-urlencoded")
                .header("origin", ep.oauth.as_str().trim_end_matches('/'))
                .header("referer", signin.as_str())
                .header("cookie", jar.header())
                .body(form(&[("username", email.trim()), ("password", password), ("csrf-token", &csrf)]))
                .send()
                .await
                .map_err(offline)?;
            jar.take(r.headers());
            let status = r.status();
            let p = Pending {
                jar,
                csrf,
                verifier,
                hid: hid.to_string(),
                sent_to: String::new(),
            };
            match status.as_u16() {
                301 | 302 | 303 | 307 | 308 => p,
                412 | 202 => {
                    let said: Value = r.json().await.unwrap_or(Value::Null);
                    if status.as_u16() == 202
                        && said["tsv_state"].is_null()
                        && said["tsv_methods"].is_null()
                        && said["next_time_in_secs"].is_null()
                    {
                        return Err(AuthError::Refused);
                    }
                    let to = sent_to(&said);
                    *pending = Some(Pending { sent_to: to.clone(), ..p });
                    return Err(AuthError::NeedsCode(to));
                }
                429 => return Err(AuthError::RateLimited),
                s if s >= 500 => return Err(AuthError::Offline(format!("Blink answered {s}"))),
                _ => return Err(AuthError::Refused),
            }
        }
    };
    // The authorization code, from the redirect.
    let authorize = ep.oauth.join("oauth/v2/authorize").expect("a path");
    let r = http
        .get(authorize)
        .header("user-agent", OAUTH_UA)
        .header("accept", "*/*")
        .header("referer", ep.oauth.join("oauth/v2/signin").expect("a path").as_str())
        .header("cookie", p.jar.header())
        .send()
        .await
        .map_err(offline)?;
    p.jar.take(r.headers());
    let location = r
        .headers()
        .get(reqwest::header::LOCATION)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
        .filter(|_| r.status().is_redirection())
        .ok_or_else(|| status_error(r.status()))?;
    let code = Url::parse(&location)
        .ok()
        .and_then(|u| u.query_pairs().find(|(k, _)| k == "code").map(|(_, v)| v.to_string()))
        .ok_or_else(|| AuthError::Other("Blink's sign-in gave no code".into()))?;
    let body = form(&[
        ("app_brand", "blink"),
        ("client_id", CLIENT_ID),
        ("code", &code),
        ("code_verifier", &p.verifier),
        ("grant_type", "authorization_code"),
        ("hardware_id", &p.hid),
        ("redirect_uri", REDIRECT_URI),
        ("scope", SCOPE),
    ]);
    let (rt, token) = token_grant(http, ep, body, false).await?;
    info!(hardware = %short(&p.hid), "signed in to Blink");
    Ok((Login { rt, hid: p.hid }, token))
}

/// Where Blink says it sent the PIN: its methods, as the app shows them.
fn sent_to(said: &Value) -> String {
    let methods: Vec<&str> = said["tsv_methods"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    match methods.first().copied().or(said["tsv_state"].as_str()) {
        Some("email") => "your email".into(),
        Some(_) | None => "your phone".into(),
    }
}

fn short(hid: &str) -> &str {
    &hid[..hid.len().min(8)]
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default)]
    expires_in: Option<u64>,
    refresh_token: String,
}

async fn token_grant(http: &reqwest::Client, ep: &Endpoints, body: String, refreshing: bool) -> Result<(String, Token), AuthError> {
    let r = http
        .post(ep.oauth.join("oauth/token").expect("a path"))
        .header("user-agent", TOKEN_UA)
        .header("accept", "*/*")
        .header("content-type", "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .await
        .map_err(offline)?;
    let status = r.status();
    if status.is_success() {
        let t: TokenResponse = r.json().await.map_err(|_| AuthError::Other("an answer without a token".into()))?;
        let lifetime = Duration::from_secs(t.expires_in.unwrap_or(3600).max(120));
        return Ok((
            t.refresh_token,
            Token {
                access: t.access_token,
                refresh_at: Instant::now() + lifetime - EXPIRY_MARGIN,
            },
        ));
    }
    match status.as_u16() {
        400 | 401 | 403 if refreshing => Err(AuthError::Revoked),
        400 | 401 | 403 => Err(AuthError::Refused),
        _ => Err(status_error(status)),
    }
}

/// A new access token for `login`; Blink answers with a new refresh token.
pub async fn refresh(http: &reqwest::Client, ep: &Endpoints, login: &Login) -> Result<(Login, Token), AuthError> {
    let body = form(&[
        ("grant_type", "refresh_token"),
        ("refresh_token", &login.rt),
        ("client_id", CLIENT_ID),
        ("scope", SCOPE),
        ("hardware_id", &login.hid),
    ]);
    let (rt, token) = token_grant(http, ep, body, true).await?;
    Ok((
        Login {
            rt,
            hid: login.hid.clone(),
        },
        token,
    ))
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
    revoked: bool,
    /// The account id and its region's host (from `tier_info`).
    home: Option<(u64, Url)>,
}

impl fmt::Debug for Account {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Account").finish_non_exhaustive()
    }
}

/// A call to Blink's API that failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ApiError {
    #[error(transparent)]
    Auth(AuthError),
    #[error("Blink's cloud didn't answer: {0}")]
    Offline(String),
    /// Blink is busy with this network (another command, a live view): `409`.
    #[error("Blink is busy with this camera's network")]
    Busy,
    #[error("Blink doesn't have that")]
    NotFound,
    #[error("Blink answered {0}")]
    Status(u16),
    #[error("{0}")]
    Other(String),
}

impl From<ApiError> for DriverError {
    fn from(e: ApiError) -> Self {
        match e {
            ApiError::Auth(a) => a.into(),
            ApiError::Offline(m) => DriverError::maker(MAKER, MakerCloudError::Unreachable(m)),
            ApiError::Busy => DriverError::Offline("Blink is busy with this camera's network; try again".into()),
            ApiError::NotFound => DriverError::Offline("Blink no longer has this device".into()),
            ApiError::Status(s) => DriverError::Other(format!("Blink answered {s}")),
            ApiError::Other(m) => DriverError::Other(m),
        }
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
                home: None,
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

    fn forget_token(&self, used: &str) {
        let mut s = self.state.lock().expect("poisoned");
        if s.token.as_ref().is_some_and(|t| t.access == used) {
            s.token = None;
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
                    debug!(hardware = %short(&next.hid), "Blink turned the refresh token over");
                    let _ = self.updates.send(next.encode());
                }
                Ok(token.access)
            }
            Err(AuthError::Revoked) => {
                warn!(hardware = %short(&login.hid), "Blink no longer accepts the hub's sign-in; sign in to Blink again");
                self.state.lock().expect("poisoned").revoked = true;
                Err(AuthError::Revoked)
            }
            Err(e) => Err(e),
        }
    }

    /// The account id and its region's API host (`tier_info`, once).
    pub async fn home(&self) -> Result<(u64, Url), ApiError> {
        if let Some(h) = self.state.lock().expect("poisoned").home.clone() {
            return Ok(h);
        }
        let access = self.access_token().await.map_err(ApiError::Auth)?;
        let url = self.ep.rest_prod.join("api/v1/users/tier_info").expect("a path");
        let r = self
            .http
            .get(url)
            .bearer_auth(&access)
            .send()
            .await
            .map_err(|e| ApiError::Offline(without_url(e)))?;
        match r.status().as_u16() {
            401 => {
                self.forget_token(&access);
                return Err(ApiError::Auth(AuthError::Revoked));
            }
            s if s >= 500 => return Err(ApiError::Offline(format!("Blink answered {s}"))),
            s if !(200..300).contains(&s) => return Err(ApiError::Status(s)),
            _ => {}
        }
        let v: Value = r.json().await.map_err(|_| ApiError::Other("Blink's tier didn't read".into()))?;
        let account = v["account_id"]
            .as_u64()
            .ok_or_else(|| ApiError::Other("Blink gave no account".into()))?;
        let rest = self
            .ep
            .rest(v["tier"].as_str().unwrap_or_default())
            .ok_or_else(|| ApiError::Other("Blink gave an unknown region".into()))?;
        self.state.lock().expect("poisoned").home = Some((account, rest.clone()));
        Ok((account, rest))
    }

    /// A call to the region's API (`path` under its host). A `401`
    /// refreshes the token and tries once more.
    pub async fn send(&self, method: reqwest::Method, path: &str, body: Option<Value>) -> Result<reqwest::Response, ApiError> {
        let (_, rest) = self.home().await?;
        let url = rest.join(path).map_err(|_| ApiError::Other("a bad path".into()))?;
        for attempt in 0..2 {
            let access = self.access_token().await.map_err(ApiError::Auth)?;
            let mut req = self.http.request(method.clone(), url.clone()).bearer_auth(&access);
            if let Some(b) = &body {
                req = req.json(b);
            }
            let r = req.send().await.map_err(|e| ApiError::Offline(without_url(e)))?;
            match r.status().as_u16() {
                401 if attempt == 0 => {
                    self.forget_token(&access);
                    continue;
                }
                401 => return Err(ApiError::Auth(AuthError::Revoked)),
                404 => return Err(ApiError::NotFound),
                409 => return Err(ApiError::Busy),
                429 => return Err(ApiError::Offline("Blink asked the hub to slow down".into())),
                s if s >= 500 => return Err(ApiError::Offline(format!("Blink answered {s}"))),
                s if !(200..300).contains(&s) => return Err(ApiError::Status(s)),
                _ => return Ok(r),
            }
        }
        Err(ApiError::Auth(AuthError::Revoked))
    }

    pub async fn json(&self, method: reqwest::Method, path: &str, body: Option<Value>) -> Result<Value, ApiError> {
        let r = self.send(method, path, body).await?;
        r.json()
            .await
            .map_err(|e| ApiError::Other(format!("Blink's answer didn't read: {}", without_url(e))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_login_round_trips_and_hides_its_token() {
        let login = Login {
            rt: "rt-secret".into(),
            hid: new_hardware_id(),
        };
        let raw = login.encode();
        assert!(raw.starts_with("blink1.") && !raw.contains("rt-secret"));
        assert_eq!(Login::decode_kept(&raw), Some(login.clone()));
        assert_eq!(Login::decode_kept("a password"), None);
        assert!(!format!("{login:?}").contains("rt-secret"));
        assert!(uuid::Uuid::parse_str(&login.hid).is_ok());
    }

    #[test]
    fn the_csrf_token_from_the_sign_in_page() {
        let html = r#"<html><script id="oauth-args" type="application/json">{"csrf-token":"c5rf","x":1}</script></html>"#;
        assert_eq!(csrf_of(html).as_deref(), Some("c5rf"));
        assert_eq!(csrf_of("<html></html>"), None);
    }

    #[test]
    fn pkce_is_s256() {
        let (v, c) = pkce();
        assert_eq!(v.len(), 43);
        assert_eq!(c, B64URL.encode(Sha256::digest(v.as_bytes())));
    }

    #[test]
    fn regions_by_tier_only_as_named() {
        let ep = Endpoints::blink();
        assert_eq!(ep.rest("u011").unwrap().as_str(), "https://rest-u011.immedia-semi.com/");
        assert_eq!(ep.rest("evil.example.com/"), None);
        assert_eq!(ep.rest(""), None);
        let at = Endpoints::at(&Url::parse("http://127.0.0.1:19220/").unwrap());
        assert_eq!(at.rest("anything").unwrap().as_str(), "http://127.0.0.1:19220/");
    }

    #[test]
    fn where_the_pin_went_and_errors() {
        assert_eq!(sent_to(&json!({"tsv_state": "required", "tsv_methods": ["sms"]})), "your phone");
        assert_eq!(sent_to(&json!({"tsv_methods": ["email"]})), "your email");
        assert_eq!(DriverError::from(AuthError::Revoked), DriverError::AuthFailed);
        assert_eq!(
            DriverError::from(AuthError::NeedsCode("your phone".into())),
            DriverError::maker("Blink", MakerCloudError::CodeNeeded("your phone".into()))
        );
    }
}
