//! The owner's Tuya cloud project and its tokens (ADR 0067).
//!
//! Tuya's IoT Development Platform gives a cloud project an **Access ID**
//! (`client_id`) and an **Access Secret**. The owner links their Smart Life
//! or Tuya Smart account to the project (the project's Devices tab, "Link
//! App Account", scanned with the app), and the project's tokens then reach
//! the linked account's devices. A token comes from `GET /v1.0/token
//! ?grant_type=1` ("simple mode": no user code, no redirect) and is renewed
//! with `GET /v1.0/token/{refresh_token}`; every request is signed with the
//! secret ([`crate::sign`]), so the secret is needed for every call, not
//! only for the token.
//!
//! What the hub keeps is the [`Login`]: the Access ID, the Access Secret
//! and the project's data center, as each camera's password (sealed with
//! the phone's key in Phone only). Tokens live in memory only: without
//! them a new one comes from the secret. Neither the secret nor a token is
//! ever logged.

use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use camstead_core::clock::Clock;
use camstead_core::driver::{DriverError, MakerCloudError};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::broadcast;
use tokio::time::Instant;
use tracing::{debug, info, warn};
use url::Url;

use crate::sign;

/// The maker's name in the hub's errors and the log.
pub const MAKER: &str = "Tuya";
/// Every call to Tuya: one that doesn't answer in this is the cloud down
/// (the app's short offline state), never a long wait.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
/// A token is renewed this long before Tuya says it expires.
const EXPIRY_MARGIN: Duration = Duration::from_secs(60);
/// The kept login's form: `tuya1.` and base64url of its JSON.
const KEPT: &str = "tuya1.";

/// Tuya's data centers. A cloud project serves the ones its owner chose;
/// an app account lives in the one of its region, and its devices are
/// reached only there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DataCenter {
    /// Western America.
    Us,
    /// Eastern America (Azure).
    UsEast,
    /// Central Europe.
    Eu,
    /// Western Europe (Azure).
    EuWest,
    India,
    China,
    Singapore,
}

impl DataCenter {
    pub const ALL: [DataCenter; 7] = [
        Self::Us,
        Self::Eu,
        Self::India,
        Self::China,
        Self::UsEast,
        Self::EuWest,
        Self::Singapore,
    ];

    /// The code kept in the login (tinytuya's region names).
    pub fn code(self) -> &'static str {
        match self {
            Self::Us => "us",
            Self::UsEast => "ue",
            Self::Eu => "eu",
            Self::EuWest => "we",
            Self::India => "in",
            Self::China => "cn",
            Self::Singapore => "sg",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|d| d.code() == code)
    }

    /// The OpenAPI's host.
    fn api_host(self) -> &'static str {
        match self {
            Self::Us => "openapi.tuyaus.com",
            Self::UsEast => "openapi-ueaz.tuyaus.com",
            Self::Eu => "openapi.tuyaeu.com",
            Self::EuWest => "openapi-weaz.tuyaeu.com",
            Self::India => "openapi.tuyain.com",
            Self::China => "openapi.tuyacn.com",
            Self::Singapore => "openapi-sg.iotbing.com",
        }
    }

    /// The message service's host, where Tuya has one (China, Western
    /// America, Central Europe, India: its documentation lists no other).
    fn mq_host(self) -> Option<&'static str> {
        match self {
            Self::Us => Some("mqe.tuyaus.com"),
            Self::Eu => Some("mqe.tuyaeu.com"),
            Self::India => Some("mqe.tuyain.com"),
            Self::China => Some("mqe.tuyacn.com"),
            Self::UsEast | Self::EuWest | Self::Singapore => None,
        }
    }

    /// The data centers to try for an account in `country` (two letters,
    /// the phone's region when the app sends it): the likely one first.
    pub fn order(country: Option<&str>) -> Vec<DataCenter> {
        const EUROPE: &[&str] = &[
            "AT", "BE", "BG", "CH", "CY", "CZ", "DE", "DK", "EE", "ES", "FI", "FR", "GB", "GR", "HR", "HU", "IE", "IS", "IT", "LT", "LU",
            "LV", "MT", "NL", "NO", "PL", "PT", "RO", "SE", "SI", "SK", "UK", "UA", "RS", "TR", "IL", "ZA",
        ];
        let first = match country.map(|c| c.trim().to_ascii_uppercase()).as_deref() {
            Some("IN") => Some(Self::India),
            Some("CN") => Some(Self::China),
            Some("SG" | "MY" | "TH" | "VN" | "ID" | "PH") => Some(Self::Singapore),
            Some(c) if EUROPE.contains(&c) => Some(Self::Eu),
            Some(_) => Some(Self::Us),
            None => None,
        };
        let mut out: Vec<DataCenter> = first.into_iter().collect();
        out.extend(Self::ALL.into_iter().filter(|d| Some(*d) != first));
        out
    }
}

/// Where one data center answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoints {
    /// The OpenAPI (`https://openapi.tuyaus.com/`).
    pub api: Url,
    /// The message service's WebSocket (`wss://mqe.tuyaus.com:8285/`);
    /// none where Tuya has none.
    pub mq: Option<Url>,
}

/// Tuya's data centers, or one stand-in for all of them (the fake, QA).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cloud {
    Tuya,
    /// Every data center at this base (`http://127.0.0.1:<port>/`); its
    /// message service at `ws://` the same address.
    At(Url),
}

impl Cloud {
    pub fn endpoints(&self, dc: DataCenter) -> Endpoints {
        match self {
            Self::Tuya => Endpoints {
                api: Url::parse(&format!("https://{}/", dc.api_host())).expect("a host"),
                mq: dc.mq_host().map(|h| Url::parse(&format!("wss://{h}:8285/")).expect("a host")),
            },
            Self::At(base) => {
                let mut mq = base.clone();
                let _ = mq.set_scheme(if base.scheme() == "https" { "wss" } else { "ws" });
                Endpoints {
                    api: base.clone(),
                    mq: Some(mq),
                }
            }
        }
    }

    /// The data centers worth trying (one, for a stand-in).
    pub fn data_centers(&self, country: Option<&str>) -> Vec<DataCenter> {
        match self {
            Self::Tuya => DataCenter::order(country),
            Self::At(_) => vec![DataCenter::Us],
        }
    }

    pub fn is_tuya(&self) -> bool {
        *self == Self::Tuya
    }
}

/// What the hub keeps for a project, as each of its cameras' password.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Login {
    /// The Access ID (`client_id`).
    #[serde(rename = "id")]
    pub access_id: String,
    /// The Access Secret: every request is signed with it.
    #[serde(rename = "s")]
    pub secret: String,
    /// The data center the linked account's devices are in ([`DataCenter::code`]).
    pub dc: String,
}

impl fmt::Debug for Login {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Login")
            .field("access_id", &self.access_id)
            .field("dc", &self.dc)
            .finish_non_exhaustive()
    }
}

impl Login {
    /// As stored: `tuya1.` and base64url of `{"id","s","dc"}`.
    pub fn encode(&self) -> String {
        format!("{KEPT}{}", B64.encode(serde_json::to_vec(self).expect("serializable")))
    }

    /// A login the hub kept (never an Access Secret typed in the add form):
    /// how a camera moved to another hub comes, and how a stored one reads.
    pub fn decode(raw: &str) -> Option<Self> {
        let bytes = B64.decode(raw.trim().strip_prefix(KEPT)?).ok()?;
        let login: Login = serde_json::from_slice(&bytes).ok()?;
        (!login.access_id.is_empty() && !login.secret.is_empty() && DataCenter::from_code(&login.dc).is_some()).then_some(login)
    }

    pub fn data_center(&self) -> DataCenter {
        DataCenter::from_code(&self.dc).unwrap_or(DataCenter::Us)
    }
}

/// A token and when to stop using it.
#[derive(Clone)]
pub struct Token {
    pub access: String,
    pub refresh: String,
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
    /// Tuya refused the Access ID or the signature (a wrong or reset
    /// secret, or a project this data center doesn't serve).
    #[error("Tuya refused the project's Access ID or Secret")]
    Refused,
    #[error("Tuya's cloud didn't answer: {0}")]
    Offline(String),
    #[error("Tuya: {0}")]
    Other(String),
}

/// A call to Tuya that failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ApiError {
    #[error(transparent)]
    Auth(AuthError),
    #[error("Tuya's cloud didn't answer: {0}")]
    Offline(String),
    /// Too many requests (1110, 1111, 1199).
    #[error("Tuya asks to slow down")]
    RateLimited,
    /// The device is offline (2001).
    #[error("Tuya says the camera is offline")]
    DeviceOffline,
    /// The project may not reach this device or API (1106: the account
    /// unlinked, or the device taken out of it).
    #[error("Tuya no longer shares this camera with the project")]
    PermissionDenied,
    /// The project's cloud development plan expired (28841002): the owner
    /// renews the trial on Tuya's platform.
    #[error("the Tuya project's cloud plan expired; renew it on Tuya's platform")]
    PlanExpired,
    /// The trial's or an API's quota is used up (28841004, 28841104).
    #[error("the Tuya project's quota is used up for now")]
    QuotaUsed,
    /// The project hasn't subscribed to this API (28841101): IoT Video
    /// Live Stream for live view.
    #[error("the Tuya project hasn't subscribed to {0}")]
    NotSubscribed(String),
    /// No such device (40000901).
    #[error("Tuya doesn't have that device")]
    NotFound,
    #[error("Tuya answered {0}: {1}")]
    Refused(i64, String),
    #[error("{0}")]
    Other(String),
}

impl From<AuthError> for DriverError {
    fn from(e: AuthError) -> Self {
        match e {
            AuthError::Refused => DriverError::AuthFailed,
            AuthError::Offline(m) => DriverError::maker(MAKER, MakerCloudError::Unreachable(m)),
            AuthError::Other(m) => DriverError::Other(m),
        }
    }
}

impl From<ApiError> for DriverError {
    fn from(e: ApiError) -> Self {
        match e {
            ApiError::Auth(a) => a.into(),
            ApiError::Offline(m) => DriverError::maker(MAKER, MakerCloudError::Unreachable(m)),
            ApiError::RateLimited => DriverError::Offline("Tuya asks to slow down; try again in a minute".into()),
            ApiError::Other(m) => DriverError::Other(m),
            e => DriverError::Offline(e.to_string()),
        }
    }
}

/// What a Tuya answer says: its result, or its error code and message.
#[derive(Deserialize)]
struct Envelope {
    #[serde(default)]
    success: bool,
    #[serde(default)]
    result: Value,
    #[serde(default)]
    code: Option<Value>,
    #[serde(default)]
    msg: Option<String>,
}

/// A Tuya error code (sent as a number or a string) as the hub's error.
pub fn api_error(code: i64, msg: &str) -> ApiError {
    match code {
        1001 | 1004 | 1005 | 2009 => ApiError::Auth(AuthError::Refused),
        1110 | 1111 | 1199 => ApiError::RateLimited,
        1013 => ApiError::Other("Tuya says the hub's clock is off".into()),
        1106 => ApiError::PermissionDenied,
        2001 => ApiError::DeviceOffline,
        28_841_002 => ApiError::PlanExpired,
        28_841_004 | 28_841_104 => ApiError::QuotaUsed,
        28_841_101 => ApiError::NotSubscribed(if msg.is_empty() { "this API".into() } else { msg.to_string() }),
        40_000_901 => ApiError::NotFound,
        c => ApiError::Refused(c, msg.to_string()),
    }
}

/// Tuya's codes for a token that's expired or not valid any more.
fn token_code(code: i64) -> bool {
    matches!(code, 1010..=1012)
}

fn code_of(v: &Option<Value>) -> i64 {
    match v {
        Some(Value::Number(n)) => n.as_i64().unwrap_or(-1),
        Some(Value::String(s)) => s.parse().unwrap_or(-1),
        _ => -1,
    }
}

/// An error without its URL (which can carry a refresh token).
pub(crate) fn without_url(e: reqwest::Error) -> String {
    if e.is_timeout() {
        "no answer in time".into()
    } else if e.is_connect() {
        "no connection".into()
    } else {
        e.without_url().to_string()
    }
}

/// An HTTP client for Tuya: short timeouts, no redirects followed, its
/// certificates checked with web PKI (Mozilla's roots on Android).
pub fn http_client() -> reqwest::Client {
    camstead_cloudkeys::http::client(REQUEST_TIMEOUT)
}

/// One signed request. `token`: the access token (none for the token's
/// own calls). The answer's `result`, or what Tuya's code says.
#[allow(clippy::too_many_arguments)]
pub async fn request(
    http: &reqwest::Client,
    ep: &Endpoints,
    clock: &dyn Clock,
    login: &Login,
    token: Option<&str>,
    method: reqwest::Method,
    path: &str,
    query: &[(String, String)],
    body: Option<&Value>,
) -> Result<(Value, Option<i64>), ApiError> {
    let body_bytes = match body {
        Some(b) => serde_json::to_vec(b).map_err(|e| ApiError::Other(e.to_string()))?,
        None => Vec::new(),
    };
    let url_signed = sign::url_to_sign(path, query);
    let t_ms = u64::try_from(clock.now().timestamp_millis()).unwrap_or(0);
    let s = sign::signed(
        &login.access_id,
        token,
        &login.secret,
        t_ms,
        method.as_str(),
        &body_bytes,
        &url_signed,
    );
    let mut url = ep
        .api
        .join(path.trim_start_matches('/'))
        .map_err(|_| ApiError::Other("a bad path".into()))?;
    if !query.is_empty() {
        url.query_pairs_mut()
            .extend_pairs(query.iter().map(|(k, v)| (k.as_str(), v.as_str())));
    }
    let mut req = http
        .request(method, url)
        .header("client_id", &login.access_id)
        .header("sign", &s.sign)
        .header("t", &s.t)
        .header("nonce", &s.nonce)
        .header("sign_method", "HMAC-SHA256")
        .header("lang", "en");
    if let Some(t) = token {
        req = req.header("access_token", t);
    }
    if body.is_some() {
        req = req.header("content-type", "application/json").body(body_bytes);
    }
    let r = req.send().await.map_err(|e| ApiError::Offline(without_url(e)))?;
    let status = r.status();
    if status.is_server_error() {
        return Err(ApiError::Offline(format!("Tuya answered {}", status.as_u16())));
    }
    let text = r.text().await.map_err(|e| ApiError::Offline(without_url(e)))?;
    let env: Envelope = serde_json::from_str(&text).map_err(|_| {
        if status.is_success() {
            ApiError::Other("Tuya's answer didn't read".into())
        } else {
            ApiError::Offline(format!("Tuya answered {}", status.as_u16()))
        }
    })?;
    if env.success {
        return Ok((env.result, None));
    }
    let code = code_of(&env.code);
    let msg = camstead_cloudkeys::redact::scrub(env.msg.as_deref().unwrap_or_default(), &[&login.secret], 120);
    if token_code(code) {
        return Ok((Value::Null, Some(code)));
    }
    Err(api_error(code, &msg))
}

#[derive(Deserialize)]
struct TokenResult {
    access_token: String,
    #[serde(default)]
    refresh_token: String,
    #[serde(default)]
    expire_time: Option<u64>,
}

fn token_from(v: Value) -> Result<Token, AuthError> {
    let t: TokenResult = serde_json::from_value(v).map_err(|_| AuthError::Other("an answer without a token".into()))?;
    let lifetime = Duration::from_secs(t.expire_time.unwrap_or(7200).max(120));
    Ok(Token {
        access: t.access_token,
        refresh: t.refresh_token,
        refresh_at: Instant::now() + lifetime - EXPIRY_MARGIN,
    })
}

fn auth_error(e: ApiError) -> AuthError {
    match e {
        ApiError::Auth(a) => a,
        ApiError::Offline(m) => AuthError::Offline(m),
        // The plan, a quota, the clock: not the secret's fault.
        e => AuthError::Other(e.to_string()),
    }
}

/// A new token for the project (simple mode: the Access ID and the
/// signature alone).
pub async fn grant(http: &reqwest::Client, ep: &Endpoints, clock: &dyn Clock, login: &Login) -> Result<Token, AuthError> {
    let query = [("grant_type".to_string(), "1".to_string())];
    match request(http, ep, clock, login, None, reqwest::Method::GET, "/v1.0/token", &query, None).await {
        Ok((v, None)) => token_from(v),
        Ok((_, Some(_))) => Err(AuthError::Refused),
        Err(e) => Err(auth_error(e)),
    }
}

/// The token renewed with its refresh token (Tuya turns both over).
pub async fn refresh(http: &reqwest::Client, ep: &Endpoints, clock: &dyn Clock, login: &Login, token: &Token) -> Result<Token, AuthError> {
    let path = format!("/v1.0/token/{}", token.refresh);
    match request(http, ep, clock, login, None, reqwest::Method::GET, &path, &[], None).await {
        Ok((v, None)) => token_from(v),
        // An old refresh token: a new grant is the way.
        Ok((_, Some(_))) => Err(AuthError::Other("the refresh token lapsed".into())),
        Err(e) => Err(auth_error(e)),
    }
}

/// A project's sign-in, shared by its cameras: the login, the token, one
/// renewal at a time, and the device list shared for a while.
pub struct Account {
    http: reqwest::Client,
    ep: Endpoints,
    clock: Arc<dyn Clock>,
    state: Mutex<State>,
    refreshing: tokio::sync::Mutex<()>,
    updates: broadcast::Sender<String>,
    /// The device list, shared by the project's cameras (Tuya counts
    /// every call against the project's quota).
    devices: Mutex<Option<(Instant, Vec<crate::api::Device>)>>,
    listing: tokio::sync::Mutex<()>,
    /// How long a device list serves ([`crate::api::DEVICES_FRESH`]).
    devices_fresh: Duration,
}

struct State {
    login: Login,
    token: Option<Token>,
    /// Tuya refused the login: nothing is tried again until the owner gives
    /// the secret again ([`Account::replace`], [`Account::offer`]).
    revoked: bool,
}

impl fmt::Debug for Account {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Account")
            .field("login", &self.state.lock().expect("poisoned").login)
            .finish_non_exhaustive()
    }
}

impl Account {
    pub fn new(http: reqwest::Client, ep: Endpoints, clock: Arc<dyn Clock>, login: Login, token: Option<Token>) -> Arc<Self> {
        Self::with_fresh(http, ep, clock, login, token, crate::api::DEVICES_FRESH)
    }

    /// [`Self::new`], its device list shared for `devices_fresh`.
    pub fn with_fresh(
        http: reqwest::Client,
        ep: Endpoints,
        clock: Arc<dyn Clock>,
        login: Login,
        token: Option<Token>,
        devices_fresh: Duration,
    ) -> Arc<Self> {
        Arc::new(Self {
            http,
            ep,
            clock,
            state: Mutex::new(State {
                login,
                token,
                revoked: false,
            }),
            refreshing: tokio::sync::Mutex::new(()),
            updates: broadcast::channel(8).0,
            devices: Mutex::new(None),
            listing: tokio::sync::Mutex::new(()),
            devices_fresh,
        })
    }

    /// How long a device list serves the project's cameras.
    pub fn devices_fresh(&self) -> Duration {
        self.devices_fresh
    }

    pub fn endpoints(&self) -> &Endpoints {
        &self.ep
    }

    pub fn clock(&self) -> &dyn Clock {
        self.clock.as_ref()
    }

    /// The newest login (the stored form is [`Login::encode`]).
    pub fn login(&self) -> Login {
        self.state.lock().expect("poisoned").login.clone()
    }

    /// Each new login (encoded), for the hub to store.
    pub fn login_updates(&self) -> broadcast::Receiver<String> {
        self.updates.subscribe()
    }

    /// Tuya refused the login.
    pub fn revoked(&self) -> bool {
        self.state.lock().expect("poisoned").revoked
    }

    /// A fresh sign-in (the secret given again) replaces the account's.
    pub fn replace(&self, login: Login, token: Option<Token>) {
        let changed = {
            let mut s = self.state.lock().expect("poisoned");
            let changed = s.login != login;
            s.login = login.clone();
            if token.is_some() || changed {
                s.token = token;
            }
            s.revoked = false;
            changed
        };
        *self.devices.lock().expect("poisoned") = None;
        if changed {
            let _ = self.updates.send(login.encode());
        }
    }

    /// A stored login came in (another camera's restore): taken when this
    /// one was refused.
    pub fn offer(&self, login: Login) {
        let mut s = self.state.lock().expect("poisoned");
        if s.login != login && s.revoked {
            s.login = login;
            s.token = None;
            s.revoked = false;
        }
    }

    /// The device list read within `max_age`.
    pub fn cached_devices(&self, max_age: Duration) -> Option<Vec<crate::api::Device>> {
        let d = self.devices.lock().expect("poisoned");
        d.as_ref().filter(|(at, _)| at.elapsed() < max_age).map(|(_, v)| v.clone())
    }

    pub fn cache_devices(&self, list: Vec<crate::api::Device>) {
        *self.devices.lock().expect("poisoned") = Some((Instant::now(), list));
    }

    /// The next device list is read afresh.
    pub fn forget_devices(&self) {
        *self.devices.lock().expect("poisoned") = None;
    }

    /// One device list read at a time.
    pub fn listing(&self) -> &tokio::sync::Mutex<()> {
        &self.listing
    }

    /// A valid access token: the one held, renewed with its refresh token
    /// when it's about to lapse, else a new grant.
    pub async fn access_token(&self) -> Result<String, AuthError> {
        if let Some(t) = self.valid_token()? {
            return Ok(t);
        }
        let _turn = self.refreshing.lock().await;
        if let Some(t) = self.valid_token()? {
            return Ok(t);
        }
        let (login, held) = {
            let s = self.state.lock().expect("poisoned");
            (s.login.clone(), s.token.clone())
        };
        let renewed = match held.filter(|t| !t.refresh.is_empty()) {
            Some(old) => match refresh(&self.http, &self.ep, self.clock.as_ref(), &login, &old).await {
                Ok(t) => {
                    debug!(project = %short(&login.access_id), "Tuya's token renewed");
                    Ok(t)
                }
                Err(AuthError::Offline(m)) => Err(AuthError::Offline(m)),
                Err(_) => grant(&self.http, &self.ep, self.clock.as_ref(), &login).await,
            },
            None => grant(&self.http, &self.ep, self.clock.as_ref(), &login).await,
        };
        match renewed {
            Ok(token) => {
                let access = token.access.clone();
                let mut s = self.state.lock().expect("poisoned");
                if s.login == login {
                    s.token = Some(token);
                }
                Ok(access)
            }
            Err(AuthError::Refused) => {
                warn!(project = %short(&login.access_id), "Tuya no longer accepts the project's Access ID or Secret; give it again");
                let mut s = self.state.lock().expect("poisoned");
                if s.login == login {
                    s.revoked = true;
                    s.token = None;
                }
                Err(AuthError::Refused)
            }
            Err(e) => Err(e),
        }
    }

    fn valid_token(&self) -> Result<Option<String>, AuthError> {
        let s = self.state.lock().expect("poisoned");
        if s.revoked {
            return Err(AuthError::Refused);
        }
        Ok(s.token.as_ref().filter(|t| Instant::now() < t.refresh_at).map(|t| t.access.clone()))
    }

    /// Drops the token Tuya stopped taking (it expired early, or the
    /// project's tokens were reset).
    fn forget_token(&self, used: &str) {
        let mut s = self.state.lock().expect("poisoned");
        if s.token.as_ref().is_some_and(|t| t.access == used) {
            // Its refresh token may still work.
            if let Some(t) = s.token.as_mut() {
                t.refresh_at = Instant::now();
            }
        }
    }

    /// A signed business call with the access token; a token Tuya says
    /// expired is renewed and the call made once more.
    pub async fn call(
        &self,
        method: reqwest::Method,
        path: &str,
        query: &[(String, String)],
        body: Option<&Value>,
    ) -> Result<Value, ApiError> {
        for _ in 0..2 {
            let access = self.access_token().await.map_err(ApiError::Auth)?;
            let login = self.login();
            match request(
                &self.http,
                &self.ep,
                self.clock.as_ref(),
                &login,
                Some(&access),
                method.clone(),
                path,
                query,
                body,
            )
            .await
            {
                Ok((v, None)) => return Ok(v),
                Ok((_, Some(code))) => {
                    debug!(code, "Tuya's token lapsed; renewing");
                    self.forget_token(&access);
                }
                Err(ApiError::Auth(AuthError::Refused)) => {
                    warn!(project = %short(&login.access_id), "Tuya refused the project's signature; give the Access Secret again");
                    let mut s = self.state.lock().expect("poisoned");
                    if s.login == login {
                        s.revoked = true;
                        s.token = None;
                    }
                    return Err(ApiError::Auth(AuthError::Refused));
                }
                Err(e) => return Err(e),
            }
        }
        Err(ApiError::Other("Tuya kept refusing a fresh token".into()))
    }
}

/// The first characters of an Access ID: enough for a log.
pub fn short(id: &str) -> &str {
    &id[..id.len().min(6)]
}

/// Signs in to one data center: a token, or why not.
pub async fn sign_in(http: &reqwest::Client, ep: &Endpoints, clock: &dyn Clock, login: &Login) -> Result<Token, AuthError> {
    let t = grant(http, ep, clock, login).await?;
    info!(project = %short(&login.access_id), dc = %login.dc, "signed in to Tuya's cloud");
    Ok(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn login() -> Login {
        Login {
            access_id: "fakeaccessid00000001".into(),
            secret: "not-a-real-tuya-secret-000000001".into(),
            dc: "eu".into(),
        }
    }

    #[test]
    fn a_login_round_trips_and_hides_its_secret() {
        let l = login();
        let raw = l.encode();
        assert!(raw.starts_with("tuya1.") && !raw.contains("not-a-real"), "{raw}");
        assert!(raw.len() < 200);
        assert_eq!(Login::decode(&raw), Some(l.clone()));
        assert_eq!(
            Login::decode("not-a-real-tuya-secret-000000001"),
            None,
            "a typed secret isn't a kept login"
        );
        assert_eq!(Login::decode("tuya1.!!"), None);
        let bad_dc = format!("tuya1.{}", B64.encode(br#"{"id":"a","s":"b","dc":"mars"}"#));
        assert_eq!(Login::decode(&bad_dc), None);
        assert_eq!(l.data_center(), DataCenter::Eu);
        let shown = format!("{l:?}");
        assert!(!shown.contains("not-a-real"), "{shown}");
    }

    #[test]
    fn data_centers_and_where_they_answer() {
        assert_eq!(DataCenter::order(Some("de"))[0], DataCenter::Eu);
        assert_eq!(DataCenter::order(Some("US"))[0], DataCenter::Us);
        assert_eq!(DataCenter::order(Some("IN"))[0], DataCenter::India);
        let all = DataCenter::order(None);
        assert_eq!(all.len(), 7);
        assert_eq!(DataCenter::order(Some("BR")).len(), 7, "each once");
        let ep = Cloud::Tuya.endpoints(DataCenter::Us);
        assert_eq!(ep.api.as_str(), "https://openapi.tuyaus.com/");
        assert_eq!(ep.mq.unwrap().as_str(), "wss://mqe.tuyaus.com:8285/");
        assert!(Cloud::Tuya.endpoints(DataCenter::Singapore).mq.is_none());
        let fake = Cloud::At(Url::parse("http://127.0.0.1:19310/").unwrap());
        let ep = fake.endpoints(DataCenter::Eu);
        assert_eq!(ep.mq.unwrap().as_str(), "ws://127.0.0.1:19310/");
        assert_eq!(fake.data_centers(Some("DE")), vec![DataCenter::Us]);
        for d in DataCenter::ALL {
            assert_eq!(DataCenter::from_code(d.code()), Some(d));
        }
    }

    #[test]
    fn tuyas_codes_map_to_the_hubs_errors() {
        assert_eq!(api_error(1004, "sign invalid"), ApiError::Auth(AuthError::Refused));
        assert_eq!(api_error(1106, "permission deny"), ApiError::PermissionDenied);
        assert_eq!(api_error(28_841_002, ""), ApiError::PlanExpired);
        assert_eq!(api_error(1199, ""), ApiError::RateLimited);
        assert_eq!(api_error(2001, ""), ApiError::DeviceOffline);
        assert!(token_code(1010) && token_code(1011) && !token_code(1004));
        assert_eq!(DriverError::from(ApiError::Auth(AuthError::Refused)), DriverError::AuthFailed);
        assert!(matches!(DriverError::from(ApiError::PlanExpired), DriverError::Offline(m) if m.contains("renew")));
        assert!(matches!(
            DriverError::from(ApiError::Offline("x".into())),
            DriverError::MakerCloud {
                error: MakerCloudError::Unreachable(_),
                ..
            }
        ));
        assert_eq!(code_of(&Some(Value::String("1010".into()))), 1010);
    }
}
