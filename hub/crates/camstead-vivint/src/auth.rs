//! Vivint's sign-in (ADR 0072), ported from vivintpy's `api.py` (MIT, see
//! NOTICE): OAuth 2.0's authorization code with PKCE at `id.vivint.com`, as
//! Vivint's iPhone app (client `ios`, redirect `vivint://app/oauth_redirect`):
//!
//! 1. `GET /oauth2/auth` (not followed) starts the sign-in and sets its
//!    cookies; a redirect that already names the app carries the code.
//! 2. `POST /idp/api/submit` with the email and password. An answer with
//!    `validate` wants the code Vivint texted or emailed, one with `mfa` an
//!    authenticator's: the hub answers `maker_code_needed`, and the same
//!    add again with `makerCode` sends it (`/idp/api/validate`, or
//!    `/idp/api/submit` with `mfa`). An answer with `url` goes on at once.
//! 3. That `url` on `id.vivint.com` redirects to the app with `?code=…`,
//!    which `POST /oauth2/token` exchanges with the verifier.
//!
//! **Kept: only the refresh token** (`vivint1.` + base64url JSON), as each
//! camera's password (sealed with the phone's key in Phone only, ADR 0044);
//! the newest when Vivint turns it over. The password goes to Vivint's
//! sign-in only, never kept; the access token and the step's cookies live
//! in memory. None of them is ever logged.

use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64URL;
use camstead_core::driver::{DriverError, MakerCloudError};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::broadcast;
use tokio::time::Instant;
use tracing::{debug, info, warn};
use url::Url;

/// The maker's name in the hub's errors, the opt-in and the log.
pub const MAKER: &str = "Vivint";
const CLIENT_ID: &str = "ios";
/// Where Vivint's sign-in ends: its iPhone app.
pub const REDIRECT: &str = "vivint://app/oauth_redirect";
const SCOPE: &str = "openid email devices email_verified";
/// What vivintpy's `MFA_REQUIRED` says.
const MFA_REQUIRED: &str = "Multi-factor authentication required";
/// Every call: one that doesn't answer in this is the cloud down.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(12);
/// An access token is refreshed this long before it lapses.
const EXPIRY_MARGIN: Duration = Duration::from_secs(60);
/// When Vivint says neither `expires_in` nor the id token's `exp`.
const DEFAULT_LIFETIME: Duration = Duration::from_secs(10 * 60);
/// How long Vivint's "slow down" holds every call (Cloudflare blocks a
/// client that keeps going for a day, as homebridge-vivint found).
pub const SLOW_HOLD: Duration = Duration::from_secs(60);
/// The kept login's form.
const KEPT: &str = "vivint1.";

/// Where Vivint's cloud answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoints {
    /// The sign-in (`oauth2/…`, `idp/api/…`).
    pub auth: Url,
    /// Vivint's API (`…/api/`).
    pub api: Url,
    /// PubNub's subscribe endpoint (`ps.pndsn.com`), where Vivint's events
    /// come.
    pub pubnub: Url,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self::vivint()
    }
}

impl Endpoints {
    /// Vivint's own (vivintpy's constants).
    pub fn vivint() -> Self {
        let u = |s: &str| Url::parse(s).expect("a URL");
        Self {
            auth: u("https://id.vivint.com/"),
            api: u("https://www.vivintsky.com/api/"),
            pubnub: u("https://ps.pndsn.com/"),
        }
    }

    /// Everything under one address (the fake cloud, QA): the sign-in at
    /// its root, `/api/…`, `/pubnub/…`.
    pub fn at(base: &Url) -> Self {
        let join = |p: &str| base.join(p).expect("a path under the base");
        Self {
            auth: base.clone(),
            api: join("api/"),
            pubnub: join("pubnub/"),
        }
    }

    pub fn is_vivint(&self) -> bool {
        *self == Self::vivint()
    }

    /// Whether `url` is the sign-in's own origin (a step's `url`, a
    /// redirect between its pages): nothing is sent anywhere else.
    fn same_auth_origin(&self, url: &Url) -> bool {
        url.scheme() == self.auth.scheme()
            && url.host_str() == self.auth.host_str()
            && url.port_or_known_default() == self.auth.port_or_known_default()
    }

    /// Whether the account's token may go to `url`: Vivint's API only.
    pub fn takes_token(&self, url: &Url) -> bool {
        url.scheme() == self.api.scheme()
            && url.host_str() == self.api.host_str()
            && url.port_or_known_default() == self.api.port_or_known_default()
    }
}

/// What the hub keeps for an account, as each of its cameras' password.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Login {
    /// Vivint's refresh token.
    pub rt: String,
}

impl fmt::Debug for Login {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Login").finish_non_exhaustive()
    }
}

impl Login {
    /// As stored: `vivint1.` and base64url of `{"rt"}`.
    pub fn encode(&self) -> String {
        format!("{KEPT}{}", B64URL.encode(serde_json::to_vec(self).expect("serializable")))
    }

    /// A login the hub kept, never something typed.
    pub fn decode_kept(raw: &str) -> Option<Self> {
        let rest = raw.trim().strip_prefix(KEPT)?;
        let login: Login = serde_json::from_slice(&B64URL.decode(rest).ok()?).ok()?;
        (!login.rt.is_empty()).then_some(login)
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

/// Which code Vivint asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MfaKind {
    /// Texted or emailed (`validate`).
    Sent,
    /// An authenticator app's (`mfa`).
    App,
}

impl MfaKind {
    fn field(self) -> &'static str {
        match self {
            Self::Sent => "code",
            Self::App => "mfa",
        }
    }

    fn endpoint(self) -> &'static str {
        match self {
            Self::Sent => "idp/api/validate",
            Self::App => "idp/api/submit",
        }
    }

    /// Where the app says the code is (`details.sentTo`): Vivint doesn't
    /// name the phone or the address.
    pub fn sent_to(self) -> &'static str {
        match self {
            Self::Sent => "your phone or email",
            Self::App => "",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AuthError {
    /// The email or password is wrong.
    #[error("Vivint refused the email or password")]
    Refused,
    /// Vivint wants its code.
    #[error("Vivint wants its code")]
    CodeNeeded(MfaKind),
    /// Vivint refused the code.
    #[error("Vivint refused that code")]
    CodeWrong,
    /// The refresh token isn't accepted any more.
    #[error("Vivint no longer accepts the hub's sign-in")]
    Revoked,
    /// Vivint asks the hub to slow down.
    #[error("Vivint holds sign-ins back for a while")]
    RateLimited,
    #[error("Vivint's cloud didn't answer: {0}")]
    Offline(String),
    #[error("Vivint: {0}")]
    Other(String),
}

impl From<AuthError> for DriverError {
    fn from(e: AuthError) -> Self {
        match e {
            AuthError::Refused | AuthError::Revoked => DriverError::AuthFailed,
            AuthError::CodeNeeded(kind) => DriverError::maker(MAKER, MakerCloudError::CodeNeeded(kind.sent_to().into())),
            AuthError::CodeWrong => DriverError::maker(MAKER, MakerCloudError::CodeWrong),
            AuthError::RateLimited => DriverError::LockedOut(Some(600)),
            AuthError::Offline(m) => DriverError::maker(MAKER, MakerCloudError::Unreachable(m)),
            AuthError::Other(m) => DriverError::Other(m),
        }
    }
}

/// An HTTPS client for Vivint's cloud: short timeouts, no redirects
/// followed (each step is read), the hub's user agent, web PKI (Mozilla's
/// roots on Android).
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

/// The sign-in's cookies on `id.vivint.com`, for its steps only.
#[derive(Clone, Default)]
pub struct Jar(Vec<(String, String)>);

impl fmt::Debug for Jar {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Jar").field("cookies", &self.0.len()).finish()
    }
}

impl Jar {
    /// Takes an answer's `Set-Cookie`s (a cleared one goes).
    pub fn take(&mut self, headers: &reqwest::header::HeaderMap) {
        for v in headers.get_all(reqwest::header::SET_COOKIE) {
            let Ok(v) = v.to_str() else { continue };
            let first = v.split(';').next().unwrap_or_default();
            let Some((name, value)) = first.split_once('=') else { continue };
            let (name, value) = (name.trim(), value.trim());
            if name.is_empty() {
                continue;
            }
            self.0.retain(|(n, _)| n != name);
            let cleared = value.is_empty() || v.to_ascii_lowercase().contains("max-age=0");
            if !cleared {
                self.0.push((name.to_string(), value.to_string()));
            }
        }
    }

    /// The `Cookie` header, when there are any.
    pub fn header(&self) -> Option<String> {
        (!self.0.is_empty()).then(|| self.0.iter().map(|(n, v)| format!("{n}={v}")).collect::<Vec<_>>().join("; "))
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// A sign-in waiting for Vivint's code: its cookies, the PKCE verifier and
/// `state`, and which code.
#[derive(Clone)]
pub struct Pending {
    pub jar: Jar,
    pub verifier: String,
    pub state: String,
    pub kind: MfaKind,
}

impl fmt::Debug for Pending {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pending").field("kind", &self.kind).finish_non_exhaustive()
    }
}

/// A PKCE verifier (vivintpy's: base64url of 40 random bytes, letters and
/// digits only) and its S256 challenge.
pub fn pkce() -> (String, String) {
    let verifier: String = B64URL
        .encode(rand::random::<[u8; 40]>())
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    let challenge = B64URL.encode(Sha256::digest(verifier.as_bytes()));
    (verifier, challenge)
}

/// What a sign-in's first steps gave.
#[derive(Debug)]
pub enum Started {
    Signed(Login, Token),
    /// Vivint wants its code; the same add comes again with it.
    Code(Pending),
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default)]
    expires_in: Option<u64>,
    #[serde(default)]
    refresh_token: Option<String>,
}

/// An access token's life from `expires_in` (`id.vivint.com`'s paths are
/// ORY Hydra's, which says it); without it, a short one: refreshing early
/// costs one call.
fn token_from(t: &TokenResponse) -> Token {
    let lifetime = t
        .expires_in
        .map(Duration::from_secs)
        .unwrap_or(DEFAULT_LIFETIME)
        .max(Duration::from_secs(120));
    Token {
        access: t.access_token.clone(),
        refresh_at: Instant::now() + lifetime - EXPIRY_MARGIN,
    }
}

/// What a Vivint error body says (`msg`, `message`, or `error` with its
/// description), for the log only: never echoed with a secret.
fn said(text: &str) -> String {
    let v: Value = serde_json::from_str(text).unwrap_or(Value::Null);
    let pick = v["msg"]
        .as_str()
        .or_else(|| v["message"].as_str())
        .or_else(|| v["error"].as_str())
        .unwrap_or_default();
    pick.chars().take(120).collect()
}

/// One step of the sign-in on `id.vivint.com`, its cookies kept: a POST of
/// `body` (vivintpy's JSON as text) or a GET.
async fn step(
    http: &reqwest::Client,
    url: Url,
    jar: &mut Jar,
    body: Option<&Value>,
) -> Result<(u16, reqwest::header::HeaderMap, String), AuthError> {
    let mut req = match body {
        Some(b) => http
            .post(url)
            .header("content-type", "text/plain;charset=UTF-8")
            .body(b.to_string()),
        None => http.get(url),
    };
    if let Some(c) = jar.header() {
        req = req.header(reqwest::header::COOKIE, c);
    }
    let r = req.send().await.map_err(|e| AuthError::Offline(without_url(e)))?;
    let status = r.status().as_u16();
    let headers = r.headers().clone();
    jar.take(&headers);
    let text = r.text().await.map_err(|e| AuthError::Offline(without_url(e)))?;
    match status {
        429 | 503 => Err(AuthError::RateLimited),
        s if s >= 500 => Err(AuthError::Offline(format!("Vivint answered {s}"))),
        _ => Ok((status, headers, text)),
    }
}

/// The code in a redirect to the app (`vivint://app/oauth_redirect?code=…`),
/// its `state` checked when Vivint gives one back.
fn code_in(location: &str, state: &str) -> Option<String> {
    if !location.starts_with(REDIRECT) {
        return None;
    }
    let url = Url::parse(location).ok()?;
    let q: Vec<(String, String)> = url.query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
    if let Some((_, s)) = q.iter().find(|(k, _)| k == "state")
        && s != state
    {
        return None;
    }
    q.into_iter().find(|(k, _)| k == "code").map(|(_, v)| v).filter(|c| !c.is_empty())
}

/// Follows a step's `url` on the sign-in's own origin to the redirect that
/// names the app: its code.
async fn follow(http: &reqwest::Client, ep: &Endpoints, jar: &mut Jar, path: &str, state: &str) -> Result<String, AuthError> {
    let mut url = ep
        .auth
        .join(path.trim())
        .map_err(|_| AuthError::Other("the sign-in's next step didn't read".into()))?;
    for _ in 0..4 {
        if !ep.same_auth_origin(&url) {
            return Err(AuthError::Other("the sign-in's next step leaves Vivint's sign-in".into()));
        }
        let (status, headers, _) = step(http, url.clone(), jar, None).await?;
        let location = headers
            .get(reqwest::header::LOCATION)
            .and_then(|l| l.to_str().ok())
            .map(str::to_string);
        match (status, location) {
            (300..=399, Some(l)) if l.starts_with(REDIRECT) => {
                return code_in(&l, state).ok_or_else(|| AuthError::Other("Vivint's redirect carried no code".into()));
            }
            (300..=399, Some(l)) => {
                url = url.join(&l).map_err(|_| AuthError::Other("Vivint's redirect didn't read".into()))?;
            }
            (400..=403, _) => return Err(AuthError::Refused),
            (s, _) => return Err(AuthError::Other(format!("Vivint's sign-in answered {s}"))),
        }
    }
    Err(AuthError::Other("Vivint's sign-in redirected too often".into()))
}

/// `POST /oauth2/token`: the tokens for a code (`authorization_code`) or a
/// refresh token. `refreshing`: a refusal is a revoked token.
async fn grant(http: &reqwest::Client, ep: &Endpoints, form: &[(&str, &str)], refreshing: bool) -> Result<TokenResponse, AuthError> {
    let mut url = ep.auth.join("oauth2/token").expect("a path");
    if refreshing {
        url.query_pairs_mut().append_pair("client_id", CLIENT_ID);
    }
    let r = http
        .post(url)
        .form(form)
        .send()
        .await
        .map_err(|e| AuthError::Offline(without_url(e)))?;
    let status = r.status().as_u16();
    let text = r.text().await.map_err(|e| AuthError::Offline(without_url(e)))?;
    match status {
        200..=299 => serde_json::from_str(&text).map_err(|_| AuthError::Other("an answer without a token".into())),
        429 | 503 => Err(AuthError::RateLimited),
        400..=403 if refreshing => {
            debug!(said = %said(&text), "Vivint refused the refresh token");
            Err(AuthError::Revoked)
        }
        400..=403 => Err(AuthError::CodeWrong),
        s if s >= 500 => Err(AuthError::Offline(format!("Vivint answered {s}"))),
        s => Err(AuthError::Other(format!("Vivint's token endpoint answered {s}"))),
    }
}

async fn exchange(http: &reqwest::Client, ep: &Endpoints, code: &str, verifier: &str) -> Result<(Login, Token), AuthError> {
    let t = grant(
        http,
        ep,
        &[
            ("grant_type", "authorization_code"),
            ("client_id", CLIENT_ID),
            ("redirect_uri", REDIRECT),
            ("code", code),
            ("code_verifier", verifier),
        ],
        false,
    )
    .await?;
    let rt = t
        .refresh_token
        .clone()
        .filter(|r| !r.is_empty())
        .ok_or_else(|| AuthError::Other("Vivint gave no refresh token".into()))?;
    Ok((Login { rt }, token_from(&t)))
}

/// A new access token for `login`; Vivint's new refresh token when it
/// turns it over, else the same.
pub async fn refresh(http: &reqwest::Client, ep: &Endpoints, login: &Login) -> Result<(Login, Token), AuthError> {
    let t = grant(http, ep, &[("grant_type", "refresh_token"), ("refresh_token", &login.rt)], true).await?;
    let rt = t
        .refresh_token
        .clone()
        .filter(|r| !r.is_empty())
        .unwrap_or_else(|| login.rt.clone());
    Ok((Login { rt }, token_from(&t)))
}

/// The submit's answer: signed in, a code wanted, or refused.
async fn after_submit(
    http: &reqwest::Client,
    ep: &Endpoints,
    (status, text): (u16, String),
    jar: &mut Jar,
    verifier: &str,
    state: &str,
) -> Result<Started, AuthError> {
    let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if (400..=403).contains(&status) {
        if said(&text) == MFA_REQUIRED {
            return Ok(Started::Code(Pending {
                jar: jar.clone(),
                verifier: verifier.into(),
                state: state.into(),
                kind: MfaKind::Sent,
            }));
        }
        return Err(AuthError::Refused);
    }
    if !(200..300).contains(&status) {
        return Err(AuthError::Other(format!("Vivint's sign-in answered {status}")));
    }
    for (key, kind) in [("validate", MfaKind::Sent), ("mfa", MfaKind::App)] {
        if v.get(key).is_some() {
            return Ok(Started::Code(Pending {
                jar: jar.clone(),
                verifier: verifier.into(),
                state: state.into(),
                kind,
            }));
        }
    }
    if let Some(next) = v["url"].as_str() {
        let code = follow(http, ep, jar, next, state).await?;
        let (login, token) = exchange(http, ep, &code, verifier).await?;
        return Ok(Started::Signed(login, token));
    }
    // vivintpy keeps such an answer as the tokens.
    if let Ok(t) = serde_json::from_value::<TokenResponse>(v)
        && let Some(rt) = t.refresh_token.clone().filter(|r| !r.is_empty())
    {
        return Ok(Started::Signed(Login { rt }, token_from(&t)));
    }
    Err(AuthError::Other("Vivint's sign-in answered in a way the hub doesn't know".into()))
}

/// Signs in with the account's email and password: the login, or Vivint's
/// code wanted ([`verify`] sends it).
pub async fn sign_in(http: &reqwest::Client, ep: &Endpoints, email: &str, password: &str) -> Result<Started, AuthError> {
    let (verifier, challenge) = pkce();
    let state = hex::encode(rand::random::<[u8; 20]>());
    let mut jar = Jar::default();
    let mut start = ep.auth.join("oauth2/auth").expect("a path");
    start
        .query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", CLIENT_ID)
        .append_pair("scope", SCOPE)
        .append_pair("redirect_uri", REDIRECT)
        .append_pair("state", &state)
        .append_pair("code_challenge", &challenge)
        .append_pair("code_challenge_method", "S256");
    let (_, headers, _) = step(http, start, &mut jar, None).await?;
    if let Some(l) = headers.get(reqwest::header::LOCATION).and_then(|l| l.to_str().ok())
        && let Some(code) = code_in(l, &state)
    {
        let (login, token) = exchange(http, ep, &code, &verifier).await?;
        return Ok(Started::Signed(login, token));
    }
    let mut submit = ep.auth.join("idp/api/submit").expect("a path");
    submit.query_pairs_mut().append_pair("client_id", CLIENT_ID);
    let body = json!({ "username": email.trim(), "password": password });
    let (status, _, text) = step(http, submit, &mut jar, Some(&body)).await?;
    let started = after_submit(http, ep, (status, text), &mut jar, &verifier, &state).await?;
    if let Started::Signed(..) = started {
        info!("signed in to Vivint");
    }
    Ok(started)
}

/// Vivint's code for a sign-in that asked for it: the login.
pub async fn verify(
    http: &reqwest::Client,
    ep: &Endpoints,
    pending: &Pending,
    email: &str,
    password: &str,
    code: &str,
) -> Result<(Login, Token), AuthError> {
    let mut jar = pending.jar.clone();
    let mut url = ep.auth.join(pending.kind.endpoint()).expect("a path");
    url.query_pairs_mut().append_pair("client_id", CLIENT_ID);
    let mut body = json!({ "username": email.trim(), "password": password });
    body[pending.kind.field()] = json!(code.trim());
    let (status, _, text) = step(http, url, &mut jar, Some(&body)).await?;
    if (400..=403).contains(&status) {
        return Err(AuthError::CodeWrong);
    }
    if !(200..300).contains(&status) {
        return Err(AuthError::Other(format!("Vivint's code check answered {status}")));
    }
    let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    let next = v["url"].as_str().ok_or(AuthError::CodeWrong)?;
    let code = follow(http, ep, &mut jar, next, &pending.state).await?;
    let signed = exchange(http, ep, &code, &pending.verifier).await?;
    info!("signed in to Vivint with its code");
    Ok(signed)
}

/// A call to Vivint's API that failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ApiError {
    #[error(transparent)]
    Auth(AuthError),
    #[error("Vivint's cloud didn't answer: {0}")]
    Offline(String),
    /// Vivint (its Cloudflare) asks the hub to slow down: nothing is sent
    /// for [`SLOW_HOLD`].
    #[error("Vivint asked the hub to slow down")]
    Slow,
    #[error("Vivint doesn't have that")]
    NotFound,
    #[error("Vivint answered {0}")]
    Status(u16),
    #[error("{0}")]
    Other(String),
}

impl From<ApiError> for DriverError {
    fn from(e: ApiError) -> Self {
        match e {
            ApiError::Auth(a) => a.into(),
            ApiError::Offline(m) => DriverError::maker(MAKER, MakerCloudError::Unreachable(m)),
            ApiError::Slow => DriverError::Offline("Vivint asked the hub to slow down; it tries again soon".into()),
            ApiError::NotFound => DriverError::Offline("Vivint no longer has this camera".into()),
            ApiError::Status(s) => DriverError::Other(format!("Vivint answered {s}")),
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
    /// Vivint refused the refresh token: nothing is tried again until a
    /// fresh sign-in ([`Account::replace`]).
    revoked: bool,
    /// Vivint asked to slow down: no call before then.
    slow_until: Option<Instant>,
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
                slow_until: None,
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

    /// Each new login (encoded), for the hub to store.
    pub fn login_updates(&self) -> broadcast::Receiver<String> {
        self.updates.subscribe()
    }

    pub fn revoked(&self) -> bool {
        self.state.lock().expect("poisoned").revoked
    }

    /// A fresh sign-in replaces the account's login.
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

    /// The stored login of another camera of the account (a restore):
    /// taken when this one gave up.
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

    /// An access token, refreshed when it's about to lapse (one refresh at
    /// a time for every camera of the account).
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
                    if s.login == login {
                        s.login = next.clone();
                        s.token = Some(token.clone());
                    }
                }
                if changed {
                    debug!("Vivint turned the refresh token over");
                    let _ = self.updates.send(next.encode());
                }
                Ok(token.access)
            }
            Err(AuthError::Revoked) => {
                warn!("Vivint no longer accepts the hub's sign-in; sign in to Vivint again");
                let mut s = self.state.lock().expect("poisoned");
                if s.login == login {
                    s.revoked = true;
                    s.token = None;
                }
                Err(AuthError::Revoked)
            }
            Err(e) => Err(e),
        }
    }

    fn slow(&self) -> bool {
        let mut s = self.state.lock().expect("poisoned");
        match s.slow_until {
            Some(t) if Instant::now() < t => true,
            Some(_) => {
                s.slow_until = None;
                false
            }
            None => false,
        }
    }

    fn hold(&self) {
        warn!("Vivint asked the hub to slow down; nothing is sent for {} s", SLOW_HOLD.as_secs());
        self.state.lock().expect("poisoned").slow_until = Some(Instant::now() + SLOW_HOLD);
    }

    /// A GET of `url` on Vivint's API with the account's token; a `401`
    /// refreshes it and tries once more. Redirects are read, never
    /// followed (a thumbnail's `302`).
    pub async fn get(&self, url: Url) -> Result<reqwest::Response, ApiError> {
        if !self.ep.takes_token(&url) {
            return Err(ApiError::Other("not Vivint's API".into()));
        }
        if self.slow() {
            return Err(ApiError::Slow);
        }
        for attempt in 0..2 {
            let access = self.access_token().await.map_err(ApiError::Auth)?;
            let r = self
                .http
                .get(url.clone())
                .bearer_auth(&access)
                .header("accept", "application/json")
                .send()
                .await
                .map_err(|e| ApiError::Offline(without_url(e)))?;
            match r.status().as_u16() {
                401 if attempt == 0 => {
                    self.forget(&access);
                    continue;
                }
                401 => return Err(ApiError::Auth(AuthError::Revoked)),
                // Cloudflare in front of Vivint's API answers 403 when it
                // throttles (homebridge-vivint): held, as 429 and 503.
                403 | 429 | 503 => {
                    self.hold();
                    return Err(ApiError::Slow);
                }
                404 => return Err(ApiError::NotFound),
                s if s >= 500 => return Err(ApiError::Offline(format!("Vivint answered {s}"))),
                s if s >= 400 => return Err(ApiError::Status(s)),
                _ => return Ok(r),
            }
        }
        Err(ApiError::Auth(AuthError::Revoked))
    }

    pub async fn json(&self, url: Url) -> Result<Value, ApiError> {
        let r = self.get(url).await?;
        r.json()
            .await
            .map_err(|e| ApiError::Other(format!("Vivint's answer didn't read: {}", without_url(e))))
    }

    /// `path` under the API.
    pub fn api(&self, path: &str) -> Result<Url, ApiError> {
        self.ep.api.join(path).map_err(|_| ApiError::Other("a bad path".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_login_round_trips_and_hides_its_token() {
        let login = Login {
            rt: "rt-not-a-real-vivint-token".into(),
        };
        let raw = login.encode();
        assert!(raw.starts_with("vivint1.") && !raw.contains("rt-not-a-real"), "{raw}");
        assert_eq!(Login::decode_kept(&raw), Some(login.clone()));
        assert_eq!(Login::decode_kept("a typed password"), None);
        assert_eq!(Login::decode_kept("vivint1.!!"), None);
        assert!(!format!("{login:?}").contains("rt-not"));
    }

    #[test]
    fn pkce_and_the_redirects_code() {
        let (v, c) = pkce();
        assert!(v.len() >= 43 && v.chars().all(|ch| ch.is_ascii_alphanumeric()), "{v}");
        assert_eq!(c, B64URL.encode(Sha256::digest(v.as_bytes())));
        assert_eq!(
            code_in("vivint://app/oauth_redirect?code=abc&state=s1", "s1").as_deref(),
            Some("abc")
        );
        assert_eq!(code_in("vivint://app/oauth_redirect?code=abc", "s1").as_deref(), Some("abc"));
        assert_eq!(code_in("vivint://app/oauth_redirect?code=abc&state=other", "s1"), None);
        assert_eq!(code_in("https://evil.test/?code=abc", "s1"), None);
    }

    #[test]
    fn cookies_come_and_go() {
        let mut jar = Jar::default();
        let mut h = reqwest::header::HeaderMap::new();
        h.append(reqwest::header::SET_COOKIE, "session=one; Path=/; HttpOnly".parse().unwrap());
        h.append(reqwest::header::SET_COOKIE, "csrf=two; Secure".parse().unwrap());
        jar.take(&h);
        assert_eq!(jar.header().as_deref(), Some("session=one; csrf=two"));
        let mut h = reqwest::header::HeaderMap::new();
        h.append(reqwest::header::SET_COOKIE, "session=three".parse().unwrap());
        h.append(reqwest::header::SET_COOKIE, "csrf=; Max-Age=0".parse().unwrap());
        jar.take(&h);
        assert_eq!(jar.header().as_deref(), Some("session=three"));
        assert_eq!(format!("{jar:?}"), "Jar { cookies: 1 }");
    }

    #[test]
    fn endpoints_and_where_the_token_goes() {
        let ep = Endpoints::vivint();
        assert!(ep.takes_token(&Url::parse("https://www.vivintsky.com/api/authuser").unwrap()));
        assert!(!ep.takes_token(&Url::parse("https://evil.test/api/authuser").unwrap()));
        assert!(!ep.takes_token(&Url::parse("http://www.vivintsky.com/api/authuser").unwrap()));
        let fake = Endpoints::at(&Url::parse("http://127.0.0.1:19600/").unwrap());
        assert_eq!(fake.api.as_str(), "http://127.0.0.1:19600/api/");
        assert_eq!(fake.pubnub.as_str(), "http://127.0.0.1:19600/pubnub/");
        assert!(fake.same_auth_origin(&Url::parse("http://127.0.0.1:19600/oauth2/continue").unwrap()));
        assert!(!fake.same_auth_origin(&Url::parse("http://127.0.0.1:19601/oauth2/continue").unwrap()));
    }

    #[test]
    fn errors_map_to_the_hubs() {
        assert_eq!(DriverError::from(AuthError::Refused), DriverError::AuthFailed);
        assert_eq!(DriverError::from(AuthError::Revoked), DriverError::AuthFailed);
        assert_eq!(
            DriverError::from(AuthError::CodeNeeded(MfaKind::Sent)),
            DriverError::maker(MAKER, MakerCloudError::CodeNeeded("your phone or email".into()))
        );
        assert_eq!(
            DriverError::from(AuthError::CodeWrong),
            DriverError::maker(MAKER, MakerCloudError::CodeWrong)
        );
        assert!(matches!(DriverError::from(ApiError::Slow), DriverError::Offline(_)));
        assert_eq!(
            said(r#"{"msg":"Invalid username and/or password"}"#),
            "Invalid username and/or password"
        );
        assert_eq!(said(r#"{"error":"invalid_grant"}"#), "invalid_grant");
    }

    #[test]
    fn a_tokens_lifetime_from_vivint() {
        let t = TokenResponse {
            access_token: "a".into(),
            expires_in: Some(3600),
            refresh_token: None,
        };
        let left = token_from(&t).refresh_at - Instant::now();
        assert!(left > Duration::from_secs(3500) && left <= Duration::from_secs(3540), "{left:?}");
        let t = TokenResponse {
            access_token: "a".into(),
            expires_in: None,
            refresh_token: None,
        };
        assert!(token_from(&t).refresh_at - Instant::now() <= DEFAULT_LIFETIME);
    }
}
