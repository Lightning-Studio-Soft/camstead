//! Wyze's sign-in and the account its cameras share.
//!
//! Wyze asks third-party apps to sign in with a developer API key the
//! owner makes on Wyze's console (developer-api-console.wyze.com; one per
//! account, valid a year): the key and its id go as the `apikey` and
//! `keyid` headers of `POST auth-prod.api.wyze.com/api/user/login`, with
//! the account's email and its password hashed three times with MD5
//! (go2rtc's `pkg/wyze`, MIT). When Wyze wants two-step verification it
//! answers with no token and the ways it offers (`mfa_options`): an
//! authenticator app's code (`TotpVerificationCode`, the app's id in
//! `mfa_details.totp_apps`), a text (`PrimaryPhone`, sent by
//! `user/login/sendSmsCode` for the answer's `sms_session_id`) or an email
//! (`Email`, `v2/user/login/sendEmailCode`); the second login adds
//! `mfa_type`, `verification_id` and `verification_code` (wyze-sdk,
//! Unlicense, and docker-wyze-bridge, read for the facts).
//!
//! The account's password and the developer key go to Wyze's sign-in only,
//! once, and are never kept. What the hub keeps is the [`Login`]: the
//! refresh token, the user id and the phone id the hub signs in as (a
//! random UUID, so Wyze sees one phone across restarts). The access token
//! stays in memory: Wyze says it lasts two days, so it's refreshed after
//! 23 hours, or when Wyze refuses it (`2001`); the refresh
//! (`app/user/refresh_token`) gives a new refresh token too, which goes
//! out on [`Account::login_updates`] for the hub to store. Nothing here is
//! ever logged.

use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use camstead_core::driver::{DriverError, MakerCloudError};
use hmac::{Hmac, KeyInit, Mac};
use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::broadcast;
use tokio::time::Instant;
use tracing::{debug, info, warn};
use url::Url;

/// The maker's name in the hub's errors (`maker_code_needed`, …).
pub const MAKER: &str = "Wyze";
/// Every call to Wyze's cloud: one that doesn't answer in this is the
/// camera offline, never a long wait.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(12);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);
/// The hub names itself, as go2rtc and the other clients do.
pub const USER_AGENT: &str = concat!("Camstead-Hub/", env!("CARGO_PKG_VERSION"));
/// The app fields every `api.wyzecam.com` call carries (go2rtc's).
pub const APP_NAME: &str = "com.hualai.WyzeCam";
pub const APP_VERSION: &str = "2.50.0";
/// Wyze's access tokens last two days: one is refreshed after this.
pub const TOKEN_FOR: Duration = Duration::from_secs(23 * 3600);
/// The kept login's prefix.
const KEPT: &str = "wyze1.";
/// DigiCert's Global Root CA, which `api.wyzecam.com` still chains to and
/// Mozilla's list no longer has (wyze-api's notes, 2026-07): trusted by
/// Wyze's client alone, beside the web's roots.
const LEGACY_ROOT: &[u8] = include_bytes!("certs/digicert-global-root-ca.der");

/// Where Wyze's cloud answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoints {
    /// The sign-in (`api/user/login`, `user/login/sendSmsCode`, …).
    pub auth: Url,
    /// The app API (`user/refresh_token`, `v2/home_page/get_object_list`,
    /// `v2/device/get_event_list`).
    pub app: Url,
    /// The web viewer's API (`app/v4/camera/get-streams`).
    pub web: Url,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self::wyze()
    }
}

impl Endpoints {
    /// Wyze's own.
    pub fn wyze() -> Self {
        let u = |s: &str| Url::parse(s).expect("a valid URL");
        Self {
            auth: u("https://auth-prod.api.wyze.com/"),
            app: u("https://api.wyzecam.com/app/"),
            web: u("https://app.wyzecam.com/"),
        }
    }

    /// Everything under one address (the fake cloud, QA): `/auth/…`,
    /// `/app/…` and `/web/…`.
    pub fn at(base: &Url) -> Self {
        let join = |p: &str| base.join(p).expect("a path under the base");
        Self {
            auth: join("auth/"),
            app: join("app/"),
            web: join("web/"),
        }
    }

    /// Whether this is Wyze's own cloud (not a test's).
    pub fn is_wyze(&self) -> bool {
        *self == Self::wyze()
    }
}

/// The developer API key and its id from Wyze's console, for a sign-in.
#[derive(Clone, PartialEq, Eq)]
pub struct DevKey {
    pub key_id: String,
    pub api_key: String,
}

impl fmt::Debug for DevKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DevKey").field("key_id", &self.key_id).finish_non_exhaustive()
    }
}

impl DevKey {
    /// From the hub's `makerKey` (`ConnectRequest::options`), trimmed.
    pub fn from_options(options: &Value) -> Option<Self> {
        let k = &options["makerKey"];
        let key_id = k["keyId"].as_str()?.trim().to_string();
        let api_key = k["apiKey"].as_str()?.trim().to_string();
        (!key_id.is_empty() && !api_key.is_empty()).then_some(Self { key_id, api_key })
    }
}

/// The password as Wyze's sign-in takes it: trimmed, then MD5 three
/// times, each in lowercase hex.
pub fn hash_password(password: &str) -> String {
    let mut s = password.trim().to_string();
    for _ in 0..3 {
        s = hex::encode(Md5::digest(s.as_bytes()));
    }
    s
}

/// What the hub keeps for an account, as each of its cameras' password.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Login {
    /// The refresh token.
    pub rt: String,
    /// Wyze's user id.
    pub uid: String,
    /// The phone id the hub signs in as (a UUID made at the first sign-in).
    pub pid: String,
}

impl fmt::Debug for Login {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Login").field("pid", &short(&self.pid)).finish_non_exhaustive()
    }
}

impl Login {
    /// As stored: `wyze1.` and base64url of `{"rt","uid","pid"}`.
    pub fn encode(&self) -> String {
        format!("{KEPT}{}", B64.encode(serde_json::to_vec(self).expect("serializable")))
    }

    /// A login the hub kept, never an account's password.
    pub fn decode_kept(raw: &str) -> Option<Self> {
        let body = raw.trim().strip_prefix(KEPT)?;
        let login: Login = serde_json::from_slice(&B64.decode(body).ok()?).ok()?;
        (!login.rt.is_empty() && !login.pid.is_empty()).then_some(login)
    }
}

/// A phone id for a first sign-in.
pub fn new_phone_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// An access token and when to refresh it.
#[derive(Clone)]
pub struct Token {
    pub access: String,
    pub refresh_at: Instant,
}

impl Token {
    pub fn new(access: String) -> Self {
        Self {
            access,
            refresh_at: Instant::now() + TOKEN_FOR,
        }
    }
}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Token")
            .field("refresh_at", &self.refresh_at)
            .finish_non_exhaustive()
    }
}

/// The second step Wyze asked for: how, and the id the code goes with.
#[derive(Clone, PartialEq, Eq)]
pub struct Pending {
    /// `TotpVerificationCode`, `PrimaryPhone` or `Email`.
    pub mfa_type: String,
    pub verification_id: String,
    pub phone_id: String,
}

impl fmt::Debug for Pending {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pending").field("mfa_type", &self.mfa_type).finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AuthError {
    /// Wyze wants its code: where it went, as the app shows it (empty for
    /// an authenticator app's).
    #[error("Wyze asks for a code")]
    NeedsCode(String),
    #[error("Wyze refused that code")]
    WrongCode,
    #[error("Wyze refused the email or password")]
    Refused,
    /// Wyze refused the developer API key or its id (made on another
    /// account, deleted, or older than its year).
    #[error("Wyze refused the API key")]
    KeyRefused,
    /// The refresh token isn't accepted any more (signed out, the password
    /// changed, 30 days unused).
    #[error("Wyze no longer accepts the hub's sign-in")]
    Revoked,
    /// Wyze holds requests back: the seconds it said, when it did.
    #[error("Wyze holds requests back for a while")]
    RateLimited(Option<u32>),
    #[error("Wyze's cloud didn't answer: {0}")]
    Offline(String),
    #[error("Wyze: {0}")]
    Other(String),
}

impl From<AuthError> for DriverError {
    fn from(e: AuthError) -> Self {
        match e {
            AuthError::NeedsCode(to) => DriverError::maker(MAKER, MakerCloudError::CodeNeeded(to)),
            AuthError::WrongCode => DriverError::maker(MAKER, MakerCloudError::CodeWrong),
            AuthError::Refused | AuthError::KeyRefused | AuthError::Revoked => DriverError::AuthFailed,
            AuthError::RateLimited(s) => DriverError::LockedOut(Some(s.unwrap_or(300))),
            AuthError::Offline(m) => DriverError::maker(MAKER, MakerCloudError::Unreachable(m)),
            AuthError::Other(m) => DriverError::Other(m),
        }
    }
}

/// The roots Wyze's client trusts: the web's (Mozilla's) and DigiCert's
/// legacy Global Root CA, for Wyze's hosts only (this client talks to
/// nothing else).
pub fn tls_config() -> rustls::ClientConfig {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    roots
        .add(rustls::pki_types::CertificateDer::from(LEGACY_ROOT))
        .expect("DigiCert's root parses");
    rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .expect("TLS 1.2 and 1.3")
        .with_root_certificates(roots)
        .with_no_client_auth()
}

/// An HTTP client for Wyze's cloud: short timeouts, no redirects, its own
/// roots.
pub fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .connect_timeout(CONNECT_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(USER_AGENT)
        .tls_backend_preconfigured(tls_config())
        .build()
        .expect("an HTTP client")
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

/// How long Wyze said to wait, from an answer's headers: `Retry-After`,
/// else `X-RateLimit-Reset-By` when `X-RateLimit-Remaining` is low
/// (Wyze's own rate headers; wyze-api, MIT).
pub fn wait_of(h: &reqwest::header::HeaderMap, now: chrono::DateTime<chrono::Utc>) -> Option<u32> {
    let text = |k: &str| h.get(k).and_then(|v| v.to_str().ok()).map(str::trim);
    if let Some(s) = text("retry-after").and_then(|s| s.parse::<u32>().ok()) {
        return Some(s.clamp(5, 3600));
    }
    let remaining = text("x-ratelimit-remaining").and_then(|s| s.parse::<u32>().ok())?;
    if remaining > LOW_REMAINING {
        return None;
    }
    let reset = text("x-ratelimit-reset-by")?;
    // `Fri Oct 23 12:02:00 GMT 2026` (docker-wyze-bridge reads it as
    // `%a %b %d %H:%M:%S %Z %Y`): the zone's name left out, read as UTC.
    let without_zone: Vec<&str> = reset.split_whitespace().filter(|w| !matches!(*w, "GMT" | "UTC" | "Z")).collect();
    let at = chrono::DateTime::parse_from_rfc2822(reset).ok().map(|t| t.to_utc()).or_else(|| {
        chrono::NaiveDateTime::parse_from_str(&without_zone.join(" "), "%a %b %d %H:%M:%S %Y")
            .ok()
            .map(|t| t.and_utc())
    });
    let secs = at.map_or(60, |t| (t - now).num_seconds().max(5));
    Some(u32::try_from(secs).unwrap_or(3600).min(3600))
}

/// Below this many requests left, the hub waits for Wyze's window to reset
/// (docker-wyze-bridge backs off at 10, wyze-api under 7).
pub const LOW_REMAINING: u32 = 10;

/// The answer of a sign-in.
pub enum SignIn {
    Done(Login, Token),
    /// Wyze asks for a code: the second step, and where the code went.
    Code(Pending, String),
}

fn auth_headers(req: reqwest::RequestBuilder, key: &DevKey, phone_id: &str) -> reqwest::RequestBuilder {
    req.header("apikey", &key.api_key)
        .header("keyid", &key.key_id)
        .header("phone-id", phone_id)
}

async fn login_call(
    http: &reqwest::Client,
    ep: &Endpoints,
    key: &DevKey,
    body: &Value,
    phone_id: &str,
    second: bool,
) -> Result<Value, AuthError> {
    let url = ep.auth.join("api/user/login").expect("a path");
    let sent = auth_headers(http.post(url), key, phone_id)
        .json(body)
        .send()
        .await
        .map_err(|e| AuthError::Offline(without_url(e)))?;
    let status = sent.status();
    let wait = wait_of(sent.headers(), chrono::Utc::now());
    let said: Value = sent.json().await.unwrap_or(Value::Null);
    if status.as_u16() == 429 {
        return Err(AuthError::RateLimited(wait));
    }
    if status.is_server_error() {
        return Err(AuthError::Offline(format!("Wyze answered {status}")));
    }
    if said["access_token"].as_str().is_some_and(|t| !t.is_empty()) || said["mfa_options"].is_array() {
        return Ok(said);
    }
    // Wyze's sign-in refuses with `errorCode` and a `description`.
    let code = said["errorCode"]
        .as_i64()
        .map(|c| c.to_string())
        .or_else(|| said["errorCode"].as_str().map(str::to_string))
        .unwrap_or_default();
    let what = said["description"]
        .as_str()
        .or(said["msg"].as_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    Err(match (status.as_u16(), code.as_str()) {
        _ if what.contains("too many") || what.contains("frequent") || code == "3044" => AuthError::RateLimited(wait),
        _ if what.contains("api key") || what.contains("apikey") || what.contains("keyid") || what.contains("key id") => {
            AuthError::KeyRefused
        }
        _ if second && (what.contains("verification") || what.contains("code")) => AuthError::WrongCode,
        (400..=403, _) | (_, "1000" | "1001" | "1004") => AuthError::Refused,
        (s, c) => AuthError::Other(format!("Wyze's sign-in answered {s} ({c})")),
    })
}

fn signed_in(said: &Value, phone_id: &str) -> Option<(Login, Token)> {
    let access = said["access_token"].as_str().filter(|t| !t.is_empty())?;
    let rt = said["refresh_token"].as_str().filter(|t| !t.is_empty())?;
    Some((
        Login {
            rt: rt.to_string(),
            uid: said["user_id"].as_str().unwrap_or_default().to_string(),
            pid: phone_id.to_string(),
        },
        Token::new(access.to_string()),
    ))
}

/// Where a code went, as the app shows it: an email masked, a phone's last
/// two digits, nothing for an authenticator app.
fn sent_to(said: &Value, how: &str) -> String {
    let details = &said["mfa_details"];
    match how {
        "PrimaryPhone" => {
            let phone = details["phone_numbers"][0]
                .as_str()
                .or(details["phone_number"].as_str())
                .unwrap_or_default();
            let digits: Vec<char> = phone.chars().filter(char::is_ascii_digit).collect();
            match digits.len() {
                n if n >= 2 => format!("***{}", digits[n - 2..].iter().collect::<String>()),
                _ => "your phone".into(),
            }
        }
        "Email" => details["email"]
            .as_str()
            .filter(|e| e.contains('@'))
            .map(camstead_cloudkeys::policy::mask)
            .unwrap_or_else(|| "your email".into()),
        _ => String::new(),
    }
}

/// Signs in with the account's email, password and the developer key.
/// `phone_id`: the one to sign in as (a new one for a first sign-in; the
/// account's own when signing in again).
pub async fn sign_in(
    http: &reqwest::Client,
    ep: &Endpoints,
    key: &DevKey,
    email: &str,
    password: &str,
    phone_id: &str,
) -> Result<SignIn, AuthError> {
    let body = json!({ "email": email.trim(), "password": hash_password(password) });
    let said = login_call(http, ep, key, &body, phone_id, false).await?;
    if let Some((login, token)) = signed_in(&said, phone_id) {
        info!(phone = %short(phone_id), "signed in to Wyze");
        return Ok(SignIn::Done(login, token));
    }
    let offered: Vec<&str> = said["mfa_options"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    // An authenticator app's code needs nothing sent: first when offered.
    if offered.contains(&"TotpVerificationCode") {
        let app = said["mfa_details"]["totp_apps"][0]["app_id"]
            .as_str()
            .ok_or_else(|| AuthError::Other("Wyze named no authenticator app".into()))?;
        let pending = Pending {
            mfa_type: "TotpVerificationCode".into(),
            verification_id: app.to_string(),
            phone_id: phone_id.to_string(),
        };
        debug!("Wyze asks for the authenticator app's code");
        return Ok(SignIn::Code(pending, String::new()));
    }
    let user = said["user_id"].as_str().unwrap_or_default();
    let (how, path, session) = if offered.contains(&"PrimaryPhone") {
        ("PrimaryPhone", "user/login/sendSmsCode", said["sms_session_id"].as_str())
    } else if offered.contains(&"Email") {
        ("Email", "v2/user/login/sendEmailCode", said["email_session_id"].as_str())
    } else {
        return Err(AuthError::Other("Wyze asked for a second step the hub doesn't know".into()));
    };
    let session = session.ok_or_else(|| AuthError::Other("Wyze's second step had no session".into()))?;
    let mut url = ep.auth.join(path).expect("a path");
    {
        let mut q = url.query_pairs_mut();
        if how == "PrimaryPhone" {
            q.append_pair("mfaPhoneType", "Primary");
        }
        q.append_pair("sessionId", session).append_pair("userId", user);
    }
    let sent = auth_headers(http.post(url), key, phone_id)
        .json(&json!({}))
        .send()
        .await
        .map_err(|e| AuthError::Offline(without_url(e)))?;
    if sent.status().as_u16() == 429 {
        return Err(AuthError::RateLimited(wait_of(sent.headers(), chrono::Utc::now())));
    }
    let back: Value = sent.json().await.unwrap_or(Value::Null);
    let id = back["session_id"]
        .as_str()
        .ok_or_else(|| AuthError::Other("Wyze didn't send the code".into()))?;
    debug!(how, "Wyze sent its code");
    let pending = Pending {
        mfa_type: how.to_string(),
        verification_id: id.to_string(),
        phone_id: phone_id.to_string(),
    };
    Ok(SignIn::Code(pending, sent_to(&said, how)))
}

/// The second step: the code Wyze sent (or the authenticator's).
pub async fn verify(
    http: &reqwest::Client,
    ep: &Endpoints,
    key: &DevKey,
    email: &str,
    password: &str,
    pending: &Pending,
    code: &str,
) -> Result<(Login, Token), AuthError> {
    let body = json!({
        "email": email.trim(),
        "password": hash_password(password),
        "mfa_type": pending.mfa_type,
        "verification_id": pending.verification_id,
        "verification_code": code.trim(),
    });
    let said = login_call(http, ep, key, &body, &pending.phone_id, true).await?;
    let (login, token) = signed_in(&said, &pending.phone_id).ok_or(AuthError::WrongCode)?;
    info!(phone = %short(&pending.phone_id), "signed in to Wyze with its code");
    Ok((login, token))
}

/// The `sc` and `sv` of each call, as go2rtc and the other clients send
/// them (Wyze seems not to check them).
pub mod sv {
    pub const SC: &str = "9f275790cab94a72bd206c8876429f3c";
    pub const DEFAULT: &str = "e1fe392906d54888a9b99b88de4162d7";
    pub const OBJECT_LIST: &str = "9d74946e652647e9b6c9d59326aef104";
    pub const EVENT_LIST: &str = "782ced6909a44d92a1f70d582bbe88be";
}

/// The fields every `api.wyzecam.com` call carries; `sv` names the call.
pub fn app_body(access: Option<&str>, phone_id: &str, sv: &str) -> Value {
    let mut v = json!({
        "sc": sv::SC,
        "sv": sv,
        "app_ver": format!("{APP_NAME}___{APP_VERSION}"),
        "app_version": APP_VERSION,
        "app_name": APP_NAME,
        "phone_system_type": 1,
        "phone_id": phone_id,
        "ts": now_ms(),
    });
    if let Some(a) = access {
        v["access_token"] = json!(a);
    }
    v
}

pub(crate) fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or_default()
}

/// What an answer's `code` says (`"1"` is done).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppCode {
    Ok,
    /// `2001`: the access token is old or refused.
    AccessToken,
    /// `2002`: Wyze no longer takes the refresh token (what the refresh
    /// answers then isn't documented; any token code is taken as this).
    RefreshToken,
    /// `3044` (`RequestsTooFrequent`), or `1000` with "too many".
    RateLimited,
    /// `3019`: the camera is offline.
    Offline,
    Other(String),
}

pub fn app_code(said: &Value) -> AppCode {
    let code = said["code"]
        .as_str()
        .map(str::to_string)
        .or_else(|| said["code"].as_i64().map(|c| c.to_string()))
        .unwrap_or_default();
    let msg = said["msg"].as_str().unwrap_or_default().to_ascii_lowercase();
    match code.as_str() {
        "1" | "0" => AppCode::Ok,
        "2001" => AppCode::AccessToken,
        _ if msg.contains("accesstokenerror") || msg.contains("access token is error") => AppCode::AccessToken,
        "2002" | "2003" | "2004" => AppCode::RefreshToken,
        "3044" => AppCode::RateLimited,
        "1000" if msg.contains("too many") => AppCode::RateLimited,
        "3019" => AppCode::Offline,
        c => AppCode::Other(c.chars().filter(char::is_ascii_alphanumeric).take(8).collect()),
    }
}

/// A new access token for `login`; Wyze answers with a new refresh token too.
pub async fn refresh(http: &reqwest::Client, ep: &Endpoints, login: &Login) -> Result<(Login, Token), AuthError> {
    let mut body = app_body(None, &login.pid, sv::DEFAULT);
    body["refresh_token"] = json!(login.rt);
    let url = ep.app.join("user/refresh_token").expect("a path");
    let sent = http
        .post(url)
        .json(&body)
        .send()
        .await
        .map_err(|e| AuthError::Offline(without_url(e)))?;
    let status = sent.status();
    let wait = wait_of(sent.headers(), chrono::Utc::now());
    if status.as_u16() == 429 {
        return Err(AuthError::RateLimited(wait));
    }
    if status.is_server_error() {
        return Err(AuthError::Offline(format!("Wyze answered {status}")));
    }
    let said: Value = sent.json().await.map_err(|e| AuthError::Offline(without_url(e)))?;
    match app_code(&said) {
        AppCode::Ok => {}
        AppCode::AccessToken | AppCode::RefreshToken => return Err(AuthError::Revoked),
        AppCode::RateLimited => return Err(AuthError::RateLimited(wait)),
        AppCode::Offline => return Err(AuthError::Offline("Wyze's refresh answered 3019".into())),
        AppCode::Other(c) => return Err(AuthError::Other(format!("Wyze's refresh answered {c}"))),
    }
    let data = &said["data"];
    let access = data["access_token"]
        .as_str()
        .filter(|t| !t.is_empty())
        .ok_or_else(|| AuthError::Other("Wyze's refresh had no token".into()))?;
    let rt = data["refresh_token"].as_str().filter(|t| !t.is_empty()).unwrap_or(&login.rt);
    Ok((
        Login {
            rt: rt.to_string(),
            ..login.clone()
        },
        Token::new(access.to_string()),
    ))
}

/// The web viewer's signature of a request (`signature2`): HMAC-MD5 of
/// the exact body, keyed by the hex MD5 of the access token and the web
/// app's secret (wyze-api's `web_create_signature`, MIT).
pub fn web_signature(access: &str, body: &[u8]) -> String {
    let key = hex::encode(Md5::digest(format!("{access}{}", web::SECRET).as_bytes()));
    let mut mac = <Hmac<Md5> as KeyInit>::new_from_slice(key.as_bytes()).expect("any key length");
    mac.update(body);
    hex::encode(mac.finalize().into_bytes())
}

/// The web viewer's app (my.wyze.com), as the clients that ask for a
/// camera's stream send it (wyze-api, wyze-node, wyze-snapshot; MIT).
pub mod web {
    pub const APP_ID: &str = "strv_e7f78e9e7738dc50";
    pub const APP_INFO: &str = "wyze_web_2.3.1";
    pub const SECRET: &str = "gbJojEBViLklgwyyDikx5ztSvKBXI5oU";
}

pub(crate) fn short(id: &str) -> &str {
    &id[..id.len().min(8)]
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
    /// Wyze refused the refresh token: nothing is tried again until the
    /// owner signs in again ([`Account::replace`]).
    revoked: bool,
    /// Wyze held requests back: none is sent before this.
    held_until: Option<Instant>,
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
                held_until: None,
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

    /// Each new login Wyze gave (encoded), for the hub to store.
    pub fn login_updates(&self) -> broadcast::Receiver<String> {
        self.updates.subscribe()
    }

    /// Wyze refused the refresh token.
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

    /// The stored login changed under the account (another camera's
    /// restore): take it if this one was refused.
    pub fn offer(&self, login: Login) {
        let mut s = self.state.lock().expect("poisoned");
        if s.login != login && s.revoked {
            s.login = login;
            s.token = None;
            s.revoked = false;
        }
    }

    /// Wyze said to hold back: nothing goes out for `secs`.
    pub fn hold(&self, secs: Option<u32>) {
        let until = Instant::now() + Duration::from_secs(u64::from(secs.unwrap_or(60)));
        let mut s = self.state.lock().expect("poisoned");
        s.held_until = Some(s.held_until.map_or(until, |t| t.max(until)));
    }

    /// The seconds left of a hold Wyze asked for, if any.
    pub fn held_for(&self) -> Option<u32> {
        let s = self.state.lock().expect("poisoned");
        s.held_until
            .and_then(|t| t.checked_duration_since(Instant::now()))
            .filter(|d| !d.is_zero())
            .map(|d| u32::try_from(d.as_secs().max(1)).unwrap_or(u32::MAX))
    }

    /// An access token: the one in memory while it's young, else a refresh.
    pub async fn access_token(&self) -> Result<String, AuthError> {
        if let Some(t) = self.valid_token()? {
            return Ok(t);
        }
        let _turn = self.refreshing.lock().await;
        // Another caller may have refreshed while this one waited.
        if let Some(t) = self.valid_token()? {
            return Ok(t);
        }
        if let Some(secs) = self.held_for() {
            return Err(AuthError::RateLimited(Some(secs)));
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
                debug!(phone = %short(&next.pid), turned_over = changed, "Wyze refreshed the access token");
                if changed {
                    let _ = self.updates.send(next.encode());
                }
                Ok(token.access)
            }
            Err(AuthError::Revoked) => {
                warn!(phone = %short(&login.pid), "Wyze no longer accepts the hub's sign-in; sign in to Wyze again");
                self.state.lock().expect("poisoned").revoked = true;
                Err(AuthError::Revoked)
            }
            Err(AuthError::RateLimited(s)) => {
                self.hold(s);
                Err(AuthError::RateLimited(s))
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

    /// Wyze refused `used` (`2001`): the next call refreshes.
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

    #[test]
    fn the_password_is_hashed_three_times() {
        let once = hex::encode(Md5::digest(b"password"));
        assert_eq!(once, "5f4dcc3b5aa765d61d8327deb882cf99");
        let three = hex::encode(Md5::digest(hex::encode(Md5::digest(once.as_bytes())).as_bytes()));
        assert_eq!(hash_password(" password "), three, "trimmed, as Wyze's clients do");
    }

    #[test]
    fn a_login_round_trips_and_hides_its_token() {
        let login = Login {
            rt: "rt-secret-value".into(),
            uid: "fake-user".into(),
            pid: "0f1e2d3c-0000-4000-8000-000000000001".into(),
        };
        let raw = login.encode();
        assert!(raw.starts_with("wyze1.") && !raw.contains("rt-secret"));
        assert_eq!(Login::decode_kept(&raw), Some(login.clone()));
        assert_eq!(Login::decode_kept("Fake-wyze-pass-1"), None, "a password isn't a kept login");
        assert!(!format!("{login:?}").contains("rt-secret"));
    }

    #[test]
    fn the_developer_key_comes_from_the_options_and_hides() {
        let k = DevKey::from_options(&json!({"makerKey": {"keyId": " id-1 ", "apiKey": "key-secret"}})).unwrap();
        assert_eq!(k.key_id, "id-1");
        assert!(!format!("{k:?}").contains("key-secret"));
        assert!(DevKey::from_options(&json!({"makerKey": {"keyId": "id-1", "apiKey": ""}})).is_none());
        assert!(DevKey::from_options(&json!({})).is_none());
    }

    #[test]
    fn app_codes_and_errors() {
        assert_eq!(app_code(&json!({"code": "1", "data": {}})), AppCode::Ok);
        assert_eq!(app_code(&json!({"code": "2001", "msg": "AccessTokenError"})), AppCode::AccessToken);
        assert_eq!(app_code(&json!({"code": 2002})), AppCode::RefreshToken);
        assert_eq!(
            app_code(&json!({"code": "3044", "msg": "RequestsTooFrequent"})),
            AppCode::RateLimited
        );
        assert_eq!(app_code(&json!({"code": "3019"})), AppCode::Offline);
        assert_eq!(
            DriverError::from(AuthError::NeedsCode("***89".into())),
            DriverError::maker("Wyze", MakerCloudError::CodeNeeded("***89".into()))
        );
        assert_eq!(DriverError::from(AuthError::KeyRefused), DriverError::AuthFailed);
        assert_eq!(
            DriverError::from(AuthError::RateLimited(Some(30))),
            DriverError::LockedOut(Some(30))
        );
        assert_eq!(
            sent_to(&json!({"mfa_details": {"phone_numbers": ["+1 555 0100 89"]}}), "PrimaryPhone"),
            "***89"
        );
        assert_eq!(sent_to(&json!({}), "TotpVerificationCode"), "");
    }

    #[test]
    fn rate_headers_say_how_long_to_wait() {
        use reqwest::header::{HeaderMap, HeaderValue};
        let now = chrono::DateTime::parse_from_rfc3339("2026-10-23T12:00:00Z").unwrap().to_utc();
        let mut h = HeaderMap::new();
        h.insert("x-ratelimit-remaining", HeaderValue::from_static("120"));
        assert_eq!(wait_of(&h, now), None, "plenty left");
        h.insert("x-ratelimit-remaining", HeaderValue::from_static("3"));
        h.insert("x-ratelimit-reset-by", HeaderValue::from_static("Fri Oct 23 12:02:00 GMT 2026"));
        assert_eq!(wait_of(&h, now), Some(120));
        let mut r = HeaderMap::new();
        r.insert("retry-after", HeaderValue::from_static("30"));
        assert_eq!(wait_of(&r, now), Some(30));
    }

    #[test]
    fn the_web_signature_is_hmac_md5_of_the_body() {
        // HMAC-MD5 as RFC 2202 test case 2 has it, through the same code.
        let mut mac = <Hmac<Md5> as KeyInit>::new_from_slice(b"Jefe").unwrap();
        mac.update(b"what do ya want for nothing?");
        assert_eq!(hex::encode(mac.finalize().into_bytes()), "750c783e6ab0b503eaa86e310a5db738");
        let a = web_signature("token-a", b"{\"nonce\":\"1\"}");
        assert_eq!(a.len(), 32);
        assert_ne!(a, web_signature("token-b", b"{\"nonce\":\"1\"}"), "keyed by the token");
        assert_ne!(a, web_signature("token-a", b"{\"nonce\":\"2\"}"), "over the body");
    }

    #[test]
    fn wyzes_client_trusts_its_legacy_root() {
        use sha2::Digest as _;
        assert_eq!(
            hex::encode(sha2::Sha256::digest(LEGACY_ROOT)),
            "4348a0e9444c78cb265e058d5e8944b4d84f9662bd26db257f8934a443c70161",
            "DigiCert Global Root CA, as DigiCert publishes it"
        );
        let _ = tls_config();
        let _ = http_client();
    }

    #[test]
    fn endpoints_under_one_address() {
        let ep = Endpoints::at(&Url::parse("http://127.0.0.1:19500/").unwrap());
        assert_eq!(
            ep.auth.join("api/user/login").unwrap().as_str(),
            "http://127.0.0.1:19500/auth/api/user/login"
        );
        assert_eq!(
            ep.app.join("v2/home_page/get_object_list").unwrap().as_str(),
            "http://127.0.0.1:19500/app/v2/home_page/get_object_list"
        );
        assert_eq!(
            ep.web.join("app/v4/camera/get-streams").unwrap().as_str(),
            "http://127.0.0.1:19500/web/app/v4/camera/get-streams"
        );
        assert!(Endpoints::wyze().is_wyze() && !ep.is_wyze());
    }
}
