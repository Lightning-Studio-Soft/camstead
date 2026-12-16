//! Arlo's sign-in and the account its cameras share.
//!
//! The steps follow ha-eisenberg's `client.py` and go-arlo's notes (both
//! MIT, see NOTICE), on `ocapi-app.arlo.com`:
//!
//! 1. `POST /api/auth` with the email and the password (base64): a token,
//!    the user id, and whether the sign-in is complete. Since 2026-10-06
//!    Arlo answers `MFA_State: DISABLED` for every account (the token works
//!    as it is); the steps below are kept for when it comes back.
//! 2. A trusted browser (a `browser_trust_…` cookie from an earlier code)
//!    skips the code: `getFactorId` with the cookie, then `startAuth`; Arlo
//!    turns the cookie over each time.
//! 3. Otherwise `getFactors`, then `startAuth` for the text or email factor:
//!    Arlo sends a code, and the owner types it; `finishAuth` with it, then
//!    `startPairingFactor` makes this hub a trusted browser.
//! 4. `GET /hmsweb/users/session/v3` on `myapi.arlo.com`: the event
//!    broker's address.
//!
//! **Arlo's tokens last two hours and Arlo gives no refresh token** (no
//! client of the references found one; each signs in again with the
//! password). So the hub keeps the account's password, with the hub's
//! device id and the trusted-browser cookie, as each camera's password
//! ([`Login`], sealed in Phone only, ADR 0044), never logged, sent only to
//! Arlo's sign-in. A sign-in the hub makes by itself never asks Arlo for a
//! code: when Arlo wants one, the camera says "Sign in to Arlo again".

use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use camstead_core::driver::{DriverError, MakerCloudError};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::broadcast;
use tokio::time::Instant;
use tracing::{debug, info, warn};
use url::Url;

/// The maker's name in the hub's errors (`maker_code_needed`, …).
pub const MAKER: &str = "Arlo";
/// What Arlo's web app sends; the sign-in host answers browsers.
const BROWSER_UA: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
/// What Arlo's iPhone app sends: `startStream` answers it with an RTSP
/// link (a browser gets DASH; ha-eisenberg, go-arlo).
pub const MOBILE_UA: &str = "Arlo/4.0 (iPhone; iOS 18.0)";
/// Every call to Arlo's cloud: one that doesn't answer in this is the
/// camera offline, never a long wait.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(12);
/// A token is renewed this long before Arlo says it expires.
const EXPIRY_MARGIN: Duration = Duration::from_secs(10 * 60);
/// What Arlo's tokens live when it doesn't say (two hours, go-arlo).
const DEFAULT_LIFETIME: Duration = Duration::from_secs(2 * 3600);

/// Where Arlo's cloud answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoints {
    /// The sign-in API (`…/api/`).
    pub auth: Url,
    /// The app API (`…/hmsweb/`).
    pub api: Url,
    /// The web app's origin, sent as `Origin` and `Referer`.
    pub origin: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self::arlo()
    }
}

impl Endpoints {
    /// Arlo's own.
    pub fn arlo() -> Self {
        Self {
            auth: Url::parse("https://ocapi-app.arlo.com/api/").expect("a URL"),
            api: Url::parse("https://myapi.arlo.com/hmsweb/").expect("a URL"),
            origin: "https://my.arlo.com".into(),
        }
    }

    /// Everything under one address (the fake cloud, QA): `/api/` and
    /// `/hmsweb/`.
    pub fn at(base: &Url) -> Self {
        Self {
            auth: base.join("api/").expect("a path"),
            api: base.join("hmsweb/").expect("a path"),
            origin: base.as_str().trim_end_matches('/').to_string(),
        }
    }

    pub fn is_arlo(&self) -> bool {
        *self == Self::arlo()
    }
}

/// What the hub keeps for an account, as each of its cameras' password.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Login {
    /// The account's password: Arlo's tokens last two hours and there is
    /// no refresh token, so signing in again needs it (ADR 0065).
    pub pw: String,
    /// A random id made at the first sign-in, sent as `X-User-Device-Id`:
    /// the "browser" Arlo trusts.
    pub did: String,
    /// The trusted-browser cookie (`browser_trust_…=…`), which skips the
    /// code; Arlo turns it over at each sign-in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bt: Option<String>,
}

impl fmt::Debug for Login {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Login")
            .field("did", &self.did)
            .field("trusted", &self.bt.is_some())
            .finish_non_exhaustive()
    }
}

const KEPT_PREFIX: &str = "arlo1.";

impl Login {
    /// A first sign-in's: the typed password and a new device id.
    pub fn new(password: &str) -> Self {
        Self {
            pw: password.to_string(),
            did: uuid::Uuid::new_v4().to_string(),
            bt: None,
        }
    }

    /// As stored: `arlo1.` and base64 of `{"pw","did","bt"}`.
    pub fn encode(&self) -> String {
        format!("{KEPT_PREFIX}{}", B64.encode(serde_json::to_vec(self).expect("serializable")))
    }

    /// A login the hub kept, never a typed password: how a restored
    /// camera, or one moved from Phone only to a hub, comes.
    pub fn decode_kept(raw: &str) -> Option<Self> {
        let rest = raw.trim().strip_prefix(KEPT_PREFIX)?;
        let login: Login = serde_json::from_slice(&B64.decode(rest).ok()?).ok()?;
        (!login.pw.is_empty() && !login.did.is_empty()).then_some(login)
    }
}

/// A signed-in session.
#[derive(Clone)]
pub struct Session {
    pub token: String,
    pub user_id: String,
    /// When to sign in again.
    pub renew_at: Instant,
    /// The event broker (`wss://…:8084` or `ssl://…:443`).
    pub mqtt_url: String,
}

impl fmt::Debug for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Session").field("renew_at", &self.renew_at).finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AuthError {
    /// Arlo sent its code: where to, as the app shows it.
    #[error("Arlo sent a code to {0}")]
    NeedsCode(String),
    #[error("Arlo refused that code")]
    WrongCode,
    #[error("Arlo refused the email or password")]
    Refused,
    /// Arlo wants its code and the hub signs in by itself: the owner signs
    /// in again (the trusted browser lapsed, or was removed in Arlo's app).
    #[error("Arlo wants its code again: sign in to Arlo again")]
    Untrusted,
    #[error("Arlo holds sign-ins back for a while")]
    RateLimited,
    #[error("Arlo's cloud didn't answer: {0}")]
    Offline(String),
    #[error("Arlo: {0}")]
    Other(String),
}

impl From<AuthError> for DriverError {
    fn from(e: AuthError) -> Self {
        match e {
            AuthError::NeedsCode(to) => DriverError::maker(MAKER, MakerCloudError::CodeNeeded(to)),
            AuthError::WrongCode => DriverError::maker(MAKER, MakerCloudError::CodeWrong),
            AuthError::Refused | AuthError::Untrusted => DriverError::AuthFailed,
            // Arlo says "wait a few hours" (ha-eisenberg): an hour, then the
            // hub may try again.
            AuthError::RateLimited => DriverError::LockedOut(Some(3600)),
            AuthError::Offline(m) => DriverError::maker(MAKER, MakerCloudError::Unreachable(m)),
            AuthError::Other(m) => DriverError::Other(m),
        }
    }
}

/// An HTTP client for Arlo's cloud: short timeouts, no redirects followed
/// (`camstead_cloudkeys::http`, the Mozilla roots in the app's hub).
pub fn http_client() -> reqwest::Client {
    camstead_cloudkeys::http::client(REQUEST_TIMEOUT)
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

/// A code asked for and not typed yet: what `finishAuth` needs.
#[derive(Clone)]
pub struct Pending {
    factor_auth_code: String,
    token: String,
    user_id: String,
    lifetime: Duration,
    /// Where Arlo sent it, masked.
    pub sent_to: String,
}

impl fmt::Debug for Pending {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pending").field("sent_to", &self.sent_to).finish_non_exhaustive()
    }
}

/// One answer of the sign-in host: its `meta`, its `data`, and the
/// trusted-browser cookie it set, if any.
struct Answer {
    code: i64,
    message: String,
    data: Value,
    trust: Option<String>,
}

fn trust_cookie(headers: &reqwest::header::HeaderMap) -> Option<String> {
    headers
        .get_all(reqwest::header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .filter_map(|v| v.split(';').next())
        .map(str::trim)
        .find(|c| c.starts_with("browser_trust_") && c.contains('='))
        .map(str::to_string)
}

async fn ocapi(
    http: &reqwest::Client,
    ep: &Endpoints,
    login: &Login,
    token: Option<&str>,
    method: reqwest::Method,
    path: &str,
    body: Option<Value>,
) -> Result<Answer, AuthError> {
    let url = ep.auth.join(path).map_err(|_| AuthError::Other("a bad path".into()))?;
    let mut req = http
        .request(method, url)
        .header("accept", "application/json, text/plain, */*")
        .header("source", "arloCamWeb")
        .header("auth-version", "2")
        .header("x-user-device-id", &login.did)
        .header("x-user-device-type", "BROWSER")
        .header("x-user-device-automation-name", B64.encode("BROWSER"))
        .header("x-service-version", "v3")
        .header("origin", &ep.origin)
        .header("referer", format!("{}/", ep.origin))
        .header("user-agent", BROWSER_UA);
    if let Some(t) = token {
        req = req.header("authorization", B64.encode(t));
    }
    if let Some(c) = &login.bt {
        req = req.header("cookie", c);
    }
    if let Some(b) = body {
        req = req.json(&b);
    }
    let r = req.send().await.map_err(|e| AuthError::Offline(without_url(e)))?;
    let status = r.status();
    let trust = trust_cookie(r.headers());
    if status.is_server_error() {
        return Err(AuthError::Offline(format!("Arlo answered {status}")));
    }
    let text = r.text().await.map_err(|e| AuthError::Offline(without_url(e)))?;
    // Arlo's firewall answers with an HTML page now and then: not a verdict
    // on the password (ha-eisenberg #32).
    let v: Value = serde_json::from_str(&text).map_err(|_| AuthError::Offline(format!("Arlo answered {status} without its JSON")))?;
    let meta = v
        .get("meta")
        .ok_or_else(|| AuthError::Offline(format!("Arlo answered {status} without its meta")))?;
    let message = meta["message"].as_str().unwrap_or_default().to_string();
    if message.eq_ignore_ascii_case("Too many requests") || status.as_u16() == 429 {
        return Err(AuthError::RateLimited);
    }
    Ok(Answer {
        code: meta["code"].as_i64().unwrap_or(i64::from(status.as_u16())),
        message,
        data: v.get("data").cloned().unwrap_or(Value::Null),
        trust,
    })
}

/// A token's lifetime from `/api/auth`'s answer: `expiresIn` is a Unix time
/// despite its name (go-arlo), `issued` the time it was made.
fn lifetime(data: &Value) -> Duration {
    let issued = data["issued"].as_u64().unwrap_or(0);
    let expires = data["expiresIn"].as_u64().unwrap_or(0);
    let secs = if expires > 1_000_000_000 && issued > 1_000_000_000 && expires > issued {
        expires - issued
    } else if expires > 0 && expires < 1_000_000_000 {
        expires
    } else {
        DEFAULT_LIFETIME.as_secs()
    };
    Duration::from_secs(secs.clamp(300, 14 * 86_400))
}

fn renew_at(lifetime: Duration) -> Instant {
    let early = if lifetime > EXPIRY_MARGIN * 2 {
        lifetime - EXPIRY_MARGIN
    } else {
        lifetime / 2
    };
    Instant::now() + early
}

/// Where Arlo says it sent the code, as the app shows it: its own masked
/// address, masked again.
fn sent_to(display: &str) -> String {
    let display = display.trim();
    if display.is_empty() {
        return String::new();
    }
    camstead_cloudkeys::policy::mask(display)
}

/// Signs in with `login`'s password. `code`: what the owner typed after
/// [`AuthError::NeedsCode`], with the `pending` that error left. `attended`:
/// the owner is adding or signing in again; the hub's own sign-ins never
/// ask Arlo for a code ([`AuthError::Untrusted`] instead). `login`'s
/// trusted-browser cookie is updated as Arlo turns it over.
pub async fn sign_in(
    http: &reqwest::Client,
    ep: &Endpoints,
    email: &str,
    login: &mut Login,
    code: Option<&str>,
    pending: &mut Option<Pending>,
    attended: bool,
) -> Result<Session, AuthError> {
    let code = code.map(str::trim).filter(|c| !c.is_empty());
    let (token, user_id, life) = match (code, pending.take()) {
        (Some(code), Some(p)) => match finish(http, ep, login, &p, code).await {
            Ok(token) => (token, p.user_id.clone(), p.lifetime),
            Err(e) => {
                if e == AuthError::WrongCode {
                    *pending = Some(p);
                }
                return Err(e);
            }
        },
        _ => {
            let a = ocapi(
                http,
                ep,
                login,
                None,
                reqwest::Method::POST,
                "auth",
                Some(json!({ "email": email.trim(), "password": B64.encode(&login.pw), "language": "en", "EnvSource": "prod" })),
            )
            .await?;
            if a.code != 200 {
                debug!(code = a.code, "Arlo refused the sign-in");
                return Err(AuthError::Refused);
            }
            let token = a.data["token"].as_str().unwrap_or_default().to_string();
            let user_id = a.data["userId"].as_str().unwrap_or_default().to_string();
            if token.is_empty() || user_id.is_empty() {
                return Err(AuthError::Other("an answer without a token".into()));
            }
            let life = lifetime(&a.data);
            let completed = a.data["authCompleted"].as_bool() == Some(true);
            let mfa_off = a.data["MFA_State"].as_str() == Some("DISABLED");
            if completed || mfa_off {
                (token, user_id, life)
            } else if let Some(t) = trusted(http, ep, login, &token, &user_id).await? {
                (t, user_id, life)
            } else if !attended {
                return Err(AuthError::Untrusted);
            } else {
                let p = request_code(http, ep, login, token, user_id, life).await?;
                let to = p.sent_to.clone();
                *pending = Some(p);
                return Err(AuthError::NeedsCode(to));
            }
        }
    };
    let mqtt_url = session_v3(http, ep, &token).await?;
    info!(device = %short(&login.did), trusted = login.bt.is_some(), "signed in to Arlo");
    Ok(Session {
        token,
        user_id,
        renew_at: renew_at(life),
        mqtt_url,
    })
}

fn short(id: &str) -> &str {
    &id[..id.len().min(8)]
}

/// The trusted browser's way in: a new token without a code, or `None`
/// when Arlo doesn't trust this browser (any more).
async fn trusted(
    http: &reqwest::Client,
    ep: &Endpoints,
    login: &mut Login,
    token: &str,
    user_id: &str,
) -> Result<Option<String>, AuthError> {
    if login.bt.is_none() {
        return Ok(None);
    }
    let a = ocapi(
        http,
        ep,
        login,
        Some(token),
        reqwest::Method::POST,
        "getFactorId",
        Some(json!({ "factorType": "BROWSER", "factorData": "", "userId": user_id })),
    )
    .await?;
    let Some(factor) = a.data["factorId"].as_str().filter(|_| a.code == 200).map(str::to_string) else {
        debug!(code = a.code, "Arlo no longer trusts this hub's browser");
        return Ok(None);
    };
    let a = ocapi(
        http,
        ep,
        login,
        Some(token),
        reqwest::Method::POST,
        "startAuth",
        Some(json!({ "factorId": factor, "factorType": "BROWSER", "userId": user_id })),
    )
    .await?;
    if let Some(c) = a.trust {
        login.bt = Some(c);
    }
    match a.data["accessToken"]["token"].as_str() {
        Some(t) if a.code == 200 && a.data["authCompleted"].as_bool() == Some(true) => Ok(Some(t.to_string())),
        _ => Ok(None),
    }
}

/// Asks Arlo to send its code by text, else by email (its app's approval
/// isn't something the hub can wait for).
async fn request_code(
    http: &reqwest::Client,
    ep: &Endpoints,
    login: &Login,
    token: String,
    user_id: String,
    lifetime: Duration,
) -> Result<Pending, AuthError> {
    // A cache-buster: the time, as Arlo's web app sends it.
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let path = format!("getFactors?data={now}");
    let a = ocapi(http, ep, login, Some(&token), reqwest::Method::GET, &path, None).await?;
    if a.code != 200 {
        return Err(AuthError::Other(format!("Arlo's factors: {} {}", a.code, a.message)));
    }
    let items = a.data["items"].as_array().cloned().unwrap_or_default();
    let pick = ["SMS", "EMAIL"]
        .iter()
        .find_map(|kind| items.iter().find(|f| f["factorType"].as_str() == Some(kind)))
        .ok_or_else(|| AuthError::Other("Arlo offers only its app's approval: add a text or email code in Arlo's settings".into()))?;
    let factor = pick["factorId"].as_str().unwrap_or_default().to_string();
    let a = ocapi(
        http,
        ep,
        login,
        Some(&token),
        reqwest::Method::POST,
        "startAuth",
        Some(json!({ "factorId": factor, "factorType": "BROWSER", "userId": user_id })),
    )
    .await?;
    let code = a.data["factorAuthCode"].as_str().filter(|_| a.code == 200).map(str::to_string);
    let Some(factor_auth_code) = code else {
        return Err(AuthError::Other(format!("Arlo didn't send its code: {}", a.code)));
    };
    Ok(Pending {
        factor_auth_code,
        token,
        user_id,
        lifetime,
        sent_to: sent_to(pick["displayName"].as_str().unwrap_or_default()),
    })
}

/// The code the owner typed; then this hub becomes a trusted browser.
async fn finish(http: &reqwest::Client, ep: &Endpoints, login: &mut Login, p: &Pending, code: &str) -> Result<String, AuthError> {
    let a = ocapi(
        http,
        ep,
        login,
        Some(&p.token),
        reqwest::Method::POST,
        "finishAuth",
        Some(json!({ "factorAuthCode": p.factor_auth_code, "otp": code, "isBrowserTrusted": true })),
    )
    .await?;
    let token = match a.data["token"].as_str() {
        Some(t) if a.code == 200 && a.data["authCompleted"].as_bool() == Some(true) => t.to_string(),
        _ => return Err(AuthError::WrongCode),
    };
    if let Some(browser) = a.data["browserAuthCode"].as_str() {
        let pair = ocapi(
            http,
            ep,
            login,
            Some(&token),
            reqwest::Method::POST,
            "startPairingFactor",
            Some(json!({ "factorType": "BROWSER", "factorData": "", "factorAuthCode": browser })),
        )
        .await?;
        match pair.trust {
            Some(c) if pair.code == 200 => login.bt = Some(c),
            _ => warn!("Arlo didn't make the hub a trusted browser: its code is asked again next time"),
        }
    }
    Ok(token)
}

async fn session_v3(http: &reqwest::Client, ep: &Endpoints, token: &str) -> Result<String, AuthError> {
    let url = ep.api.join("users/session/v3").expect("a path");
    let r = with_api_headers(http.get(url), ep, token, None, false)
        .send()
        .await
        .map_err(|e| AuthError::Offline(without_url(e)))?;
    if r.status().is_server_error() {
        return Err(AuthError::Offline(format!("Arlo answered {}", r.status())));
    }
    let v: Value = r.json().await.map_err(|e| AuthError::Offline(without_url(e)))?;
    if v["success"].as_bool() != Some(true) {
        return Err(AuthError::Refused);
    }
    Ok(v["data"]["mqttUrl"].as_str().unwrap_or_default().to_string())
}

/// The app API's headers: the raw token, the device's base station
/// (`xCloudId`), and Arlo's iPhone app's user agent where `mobile`.
pub(crate) fn with_api_headers(
    req: reqwest::RequestBuilder,
    ep: &Endpoints,
    token: &str,
    xcloud: Option<&str>,
    mobile: bool,
) -> reqwest::RequestBuilder {
    let mut req = req
        .header("accept", "application/json")
        .header("authorization", token)
        .header("auth-version", "2")
        .header("schemaversion", "1")
        .header("origin", &ep.origin)
        .header("referer", format!("{}/", ep.origin))
        .header("user-agent", if mobile { MOBILE_UA } else { BROWSER_UA });
    if mobile {
        req = req.header("x-user-device-type", "PHONE");
    }
    if let Some(x) = xcloud {
        req = req.header("xcloudid", x);
    }
    req
}

/// An account's sign-in, shared by its cameras.
pub struct Account {
    http: reqwest::Client,
    ep: Endpoints,
    email: String,
    state: Mutex<State>,
    turn: tokio::sync::Mutex<()>,
    updates: broadcast::Sender<String>,
}

struct State {
    login: Login,
    session: Option<Session>,
    /// Arlo refused the kept password, or wants its code: nothing is tried
    /// again until the owner signs in again ([`Account::replace`]).
    revoked: bool,
}

impl fmt::Debug for Account {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Account").finish_non_exhaustive()
    }
}

/// A call to the app API that failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ApiError {
    #[error(transparent)]
    Auth(AuthError),
    #[error("Arlo's cloud didn't answer: {0}")]
    Offline(String),
    /// Arlo's own error code and message (`2217`: no such device).
    #[error("Arlo answered {code}: {message}")]
    Arlo { code: String, message: String },
    #[error("{0}")]
    Other(String),
}

impl From<ApiError> for DriverError {
    fn from(e: ApiError) -> Self {
        match e {
            ApiError::Auth(a) => a.into(),
            ApiError::Offline(m) => DriverError::maker(MAKER, MakerCloudError::Unreachable(m)),
            ApiError::Arlo { code, .. } if code == "2217" => DriverError::Offline("Arlo no longer has this device".into()),
            ApiError::Arlo { code, message } => DriverError::Other(format!("Arlo answered {code}: {message}")),
            ApiError::Other(m) => DriverError::Other(m),
        }
    }
}

impl Account {
    pub fn new(http: reqwest::Client, ep: Endpoints, email: &str, login: Login, session: Option<Session>) -> Arc<Self> {
        Arc::new(Self {
            http,
            ep,
            email: email.trim().to_string(),
            state: Mutex::new(State {
                login,
                session,
                revoked: false,
            }),
            turn: tokio::sync::Mutex::new(()),
            updates: broadcast::channel(8).0,
        })
    }

    pub fn endpoints(&self) -> &Endpoints {
        &self.ep
    }

    pub fn http(&self) -> &reqwest::Client {
        &self.http
    }

    /// The newest login (stored as [`Login::encode`]).
    pub fn login(&self) -> Login {
        self.state.lock().expect("poisoned").login.clone()
    }

    /// Each new login (encoded: the trusted-browser cookie turned over),
    /// for the hub to store.
    pub fn login_updates(&self) -> broadcast::Receiver<String> {
        self.updates.subscribe()
    }

    pub fn revoked(&self) -> bool {
        self.state.lock().expect("poisoned").revoked
    }

    /// A fresh sign-in replaces the account's login and session.
    pub fn replace(&self, login: Login, session: Session) {
        {
            let mut s = self.state.lock().expect("poisoned");
            s.login = login.clone();
            s.session = Some(session);
            s.revoked = false;
        }
        let _ = self.updates.send(login.encode());
    }

    /// The stored login changed under the account (a restore of another
    /// camera of it): taken when the account had given up.
    pub fn offer(&self, login: Login) {
        let mut s = self.state.lock().expect("poisoned");
        if s.login != login && s.revoked {
            s.login = login;
            s.session = None;
            s.revoked = false;
        }
    }

    fn valid(&self) -> Result<Option<Session>, AuthError> {
        let s = self.state.lock().expect("poisoned");
        if s.revoked {
            return Err(AuthError::Untrusted);
        }
        Ok(s.session.clone().filter(|x| Instant::now() < x.renew_at))
    }

    /// Forgets the session Arlo refused (`2015`, a broker's refusal).
    pub fn forget(&self, token: &str) {
        let mut s = self.state.lock().expect("poisoned");
        if s.session.as_ref().is_some_and(|x| x.token == token) {
            s.session = None;
        }
    }

    /// A session, signed in again when it's about to lapse (with the kept
    /// password and the trusted browser; never asking for a code).
    pub async fn session(&self) -> Result<Session, AuthError> {
        if let Some(s) = self.valid()? {
            return Ok(s);
        }
        let _turn = self.turn.lock().await;
        if let Some(s) = self.valid()? {
            return Ok(s);
        }
        let before = self.login();
        let mut login = before.clone();
        let r = sign_in(&self.http, &self.ep, &self.email, &mut login, None, &mut None, false).await;
        if login != before {
            self.state.lock().expect("poisoned").login = login.clone();
            debug!(device = %short(&login.did), "Arlo turned the trusted browser over");
            let _ = self.updates.send(login.encode());
        }
        match r {
            Ok(s) => {
                self.state.lock().expect("poisoned").session = Some(s.clone());
                Ok(s)
            }
            Err(e @ (AuthError::Refused | AuthError::Untrusted)) => {
                warn!(device = %short(&login.did), "Arlo no longer takes the hub's sign-in; sign in to Arlo again");
                self.state.lock().expect("poisoned").revoked = true;
                Err(e)
            }
            Err(e) => Err(e),
        }
    }

    /// A call to the app API (`path` under `hmsweb/`), its `data` on
    /// success. A refused token (`2015`, a 401) signs in again and tries
    /// once more.
    pub async fn api(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<Value>,
        xcloud: Option<&str>,
        mobile: bool,
    ) -> Result<Value, ApiError> {
        let url = self.ep.api.join(path).map_err(|_| ApiError::Other("a bad path".into()))?;
        for attempt in 0..2 {
            let session = self.session().await.map_err(ApiError::Auth)?;
            let mut req = with_api_headers(
                self.http.request(method.clone(), url.clone()),
                &self.ep,
                &session.token,
                xcloud,
                mobile,
            );
            if let Some(b) = &body {
                req = req.json(b);
            }
            let r = req.send().await.map_err(|e| ApiError::Offline(without_url(e)))?;
            let status = r.status();
            if status.is_server_error() {
                return Err(ApiError::Offline(format!("Arlo answered {status}")));
            }
            if status.as_u16() == 401 && attempt == 0 {
                self.forget(&session.token);
                continue;
            }
            let v: Value = r
                .json()
                .await
                .map_err(|_| ApiError::Offline(format!("Arlo answered {status} without its JSON")))?;
            if v["success"].as_bool() == Some(true) {
                return Ok(v.get("data").cloned().unwrap_or(Value::Null));
            }
            let code = match &v["data"]["error"] {
                Value::String(s) => s.clone(),
                Value::Number(n) => n.to_string(),
                _ => status.as_u16().to_string(),
            };
            if code == "2015" && attempt == 0 {
                self.forget(&session.token);
                continue;
            }
            if code == "2015" || status.as_u16() == 401 {
                return Err(ApiError::Auth(AuthError::Untrusted));
            }
            let message = v["data"]["message"].as_str().unwrap_or_default().to_string();
            return Err(ApiError::Arlo { code, message });
        }
        Err(ApiError::Auth(AuthError::Untrusted))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_login_round_trips_and_hides_its_secrets() {
        let mut login = Login::new("Secret-pass-1");
        login.bt = Some("browser_trust_77=abc123".into());
        let raw = login.encode();
        assert!(raw.starts_with("arlo1.") && !raw.contains("Secret"));
        assert_eq!(Login::decode_kept(&raw), Some(login.clone()));
        assert_eq!(Login::decode_kept("Secret-pass-1"), None, "a typed password isn't a kept login");
        let dbg = format!("{login:?}");
        assert!(!dbg.contains("Secret") && !dbg.contains("abc123"), "{dbg}");
        assert_eq!(login.did.len(), 36);
    }

    #[test]
    fn lifetimes_as_arlo_says_them() {
        assert_eq!(
            lifetime(&json!({"issued": 1_760_000_000u64, "expiresIn": 1_760_007_200u64})),
            Duration::from_secs(7200)
        );
        assert_eq!(lifetime(&json!({"expiresIn": 3600})), Duration::from_secs(3600));
        assert_eq!(lifetime(&json!({})), DEFAULT_LIFETIME);
        assert_eq!(lifetime(&json!({"expiresIn": 5})), Duration::from_secs(300));
    }

    #[test]
    fn endpoints_under_one_address() {
        let ep = Endpoints::at(&Url::parse("http://127.0.0.1:19210/").unwrap());
        assert_eq!(ep.auth.join("auth").unwrap().as_str(), "http://127.0.0.1:19210/api/auth");
        assert_eq!(
            ep.api.join("v2/users/devices").unwrap().as_str(),
            "http://127.0.0.1:19210/hmsweb/v2/users/devices"
        );
        assert_eq!(ep.origin, "http://127.0.0.1:19210");
        assert!(Endpoints::arlo().is_arlo() && !ep.is_arlo());
    }

    #[test]
    fn errors_map_to_the_hubs() {
        assert_eq!(
            DriverError::from(AuthError::NeedsCode("o***@example.com".into())),
            DriverError::maker("Arlo", MakerCloudError::CodeNeeded("o***@example.com".into()))
        );
        assert_eq!(DriverError::from(AuthError::Untrusted), DriverError::AuthFailed);
        assert_eq!(DriverError::from(AuthError::RateLimited), DriverError::LockedOut(Some(3600)));
        assert_eq!(sent_to("ow****@example.com"), "o***@example.com");
        assert_eq!(sent_to("+1 ***-***-0100"), "***00");
    }

    #[test]
    fn the_trust_cookie_is_found() {
        let mut h = reqwest::header::HeaderMap::new();
        h.append(reqwest::header::SET_COOKIE, "other=1; Path=/".parse().unwrap());
        h.append(
            reqwest::header::SET_COOKIE,
            "browser_trust_77=tok-9; Path=/; HttpOnly; Max-Age=1209600".parse().unwrap(),
        );
        assert_eq!(trust_cookie(&h).as_deref(), Some("browser_trust_77=tok-9"));
    }
}
