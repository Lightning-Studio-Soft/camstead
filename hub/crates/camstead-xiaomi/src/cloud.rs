//! Xiaomi's account and device API (ported from go2rtc's
//! `pkg/xiaomi/cloud.go` and `internal/xiaomi/xiaomi.go`, MIT).
//!
//! - **Login** (`account.xiaomi.com`): `serviceLogin` for the form's
//!   tokens, `serviceLoginAuth2` with the MD5 of the password, then the
//!   `location` it answers, followed by hand: its redirects set the
//!   session's cookies (`userId`, `serviceToken`) and say `ssecurity` in an
//!   `Extension-Pragma` header. A code check (`notificationUrl`) sends a
//!   code to the owner's email or phone; the owner's code then finishes the
//!   login. A captcha isn't answered.
//! - **The API** (`{region}.api.io.mi.com/app`): each request's `data`
//!   and its hash are RC4-encrypted with a key made from `ssecurity` and a
//!   fresh nonce, and signed with SHA-1; the answer is encrypted the same
//!   way.
//!
//! The password goes to `serviceLoginAuth2` only. Nothing is followed
//! outside Xiaomi's hosts (or the endpoints a test gave).

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::Value;
use tracing::debug;

use crate::crypto;

/// Where Xiaomi's servers are.
#[derive(Debug, Clone)]
pub struct Endpoints {
    /// The account server: `https://account.xiaomi.com`.
    pub account: String,
    /// The API's base for a region with `{region}` in it; `None` for
    /// Xiaomi's own (`https://{region}.api.io.mi.com/app`, China's without
    /// a region).
    pub api: Option<String>,
    /// The regions a camera is looked for in, in this order.
    pub regions: Vec<String>,
    /// The port cameras answer CS2's LAN search on.
    pub cs2_port: u16,
    /// The port cameras answer TUTK on at home (ADR 0082).
    pub tutk_port: u16,
    /// Each request to Xiaomi's servers.
    pub timeout: Duration,
}

/// Xiaomi's regions (go2rtc's `GetBaseURL`): China, Germany (Europe),
/// India, Russia, Singapore, the US.
pub const REGIONS: [&str; 6] = ["cn", "de", "i2", "ru", "sg", "us"];

impl Endpoints {
    pub fn xiaomi() -> Self {
        Self {
            account: "https://account.xiaomi.com".into(),
            api: None,
            regions: REGIONS.iter().map(|r| r.to_string()).collect(),
            cs2_port: 32108,
            tutk_port: camstead_tutk::LAN_PORT,
            timeout: Duration::from_secs(8),
        }
    }

    /// The fakes' (the `qa` feature): every server at `base`
    /// (`http://127.0.0.1:port`), the API at `{base}/{region}/app`.
    pub fn at(base: &str, cs2_port: u16) -> Self {
        let base = base.trim_end_matches('/');
        Self {
            account: base.to_string(),
            api: Some(format!("{base}/{{region}}/app")),
            regions: REGIONS.iter().map(|r| r.to_string()).collect(),
            cs2_port,
            tutk_port: camstead_tutk::LAN_PORT,
            timeout: Duration::from_secs(8),
        }
    }

    pub fn api_base(&self, region: &str) -> String {
        match &self.api {
            Some(t) => t.replace("{region}", region),
            None => match region {
                "de" | "i2" | "ru" | "sg" | "us" => format!("https://{region}.api.io.mi.com/app"),
                _ => "https://api.io.mi.com/app".into(),
            },
        }
    }

    /// Whether a URL a Xiaomi server answered may be followed: Xiaomi's
    /// own hosts, or those of the endpoints a test gave.
    fn allowed(&self, url: &str) -> bool {
        let Ok(u) = url::Url::parse(url) else { return false };
        let Some(host) = u.host_str() else { return false };
        let ours = |base: &str| url::Url::parse(base).ok().and_then(|b| b.host_str().map(str::to_string)).as_deref() == Some(host);
        if ours(&self.account) || self.api.as_deref().is_some_and(|a| ours(&a.replace("{region}", "cn"))) {
            return true;
        }
        self.api.is_none() && u.scheme() == "https" && (host.ends_with(".xiaomi.com") || host.ends_with(".mi.com"))
    }
}

/// A logged-in session: what the API's requests carry.
#[derive(Clone)]
pub struct Session {
    pub user_id: String,
    c_user_id: String,
    service_token: String,
    ssecurity: Vec<u8>,
    /// Logs in again without the password.
    pass_token: String,
}

impl fmt::Debug for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Session(<redacted>)")
    }
}

impl Session {
    fn cookies(&self) -> String {
        format!(
            "userId={}; cUserId={}; serviceToken={}",
            self.user_id, self.c_user_id, self.service_token
        )
    }

    /// The secrets in it, for [`camstead_cloudkeys::redact::scrub`].
    pub fn secrets(&self) -> Vec<String> {
        vec![self.service_token.clone(), self.pass_token.clone(), self.user_id.clone()]
    }
}

/// A code check in progress: what finishing it needs.
#[derive(Clone)]
pub struct Verify {
    flag: String,
    identity_session: String,
    /// Where the code went, masked by Xiaomi.
    pub to: String,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CloudError {
    /// The account or its password was refused.
    #[error("the account's login was refused")]
    Refused,
    /// Xiaomi sent a code (to this masked address).
    #[error("a code was sent to {0}")]
    CodeNeeded(String),
    #[error("Xiaomi wants a captcha solved")]
    Captcha,
    /// The session ended: log in again.
    #[error("the session ended")]
    Expired,
    /// The servers didn't answer, or not as expected.
    #[error("{0}")]
    Unreachable(String),
    /// The camera needs what Camstead doesn't speak.
    #[error("{0}")]
    Unsupported(String),
}

/// A login's outcome when it isn't a session.
pub enum Login {
    Session(Session),
    /// A code went out; finish with [`Cloud::verify`].
    Code(Verify),
}

/// HTTPS to Xiaomi with one device id (the `deviceId` cookie a login
/// carries: the same for every login of this hub run).
pub struct Cloud {
    http: reqwest::Client,
    pub endpoints: Arc<Endpoints>,
    device_id: String,
}

const SID: &str = "xiaomiio";
const PREFIX: &str = "&&&START&&&";

fn unreachable(e: impl fmt::Display) -> CloudError {
    CloudError::Unreachable(e.to_string())
}

/// A login server's JSON, after its `&&&START&&&`.
fn login_json(body: &str) -> Result<Value, CloudError> {
    let json = body
        .strip_prefix(PREFIX)
        .ok_or_else(|| CloudError::Unreachable("Xiaomi's login answered something else".into()))?;
    serde_json::from_str(json).map_err(|_| CloudError::Unreachable("Xiaomi's login answered something else".into()))
}

fn s(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or_default().to_string()
}

fn set_cookies(resp: &reqwest::Response) -> Vec<(String, String)> {
    resp.headers()
        .get_all(reqwest::header::SET_COOKIE)
        .iter()
        .filter_map(|h| h.to_str().ok())
        .filter_map(|c| c.split(';').next())
        .filter_map(|kv| kv.split_once('='))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .collect()
}

fn form(pairs: &[(&str, &str)]) -> String {
    let mut f = url::form_urlencoded::Serializer::new(String::new());
    for (k, v) in pairs {
        f.append_pair(k, v);
    }
    f.finish()
}

impl Cloud {
    pub fn new(endpoints: Arc<Endpoints>) -> Self {
        let device_id: String = (0..16)
            .map(|_| {
                const ALNUM: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
                char::from(ALNUM[rand::random_range(0..ALNUM.len())])
            })
            .collect();
        Self {
            http: camstead_cloudkeys::http::client(endpoints.timeout),
            endpoints,
            device_id,
        }
    }

    async fn get(&self, url: &str, cookie: Option<&str>) -> Result<reqwest::Response, CloudError> {
        if !self.endpoints.allowed(url) {
            return Err(CloudError::Unreachable("Xiaomi pointed somewhere else".into()));
        }
        let mut req = self.http.get(url);
        if let Some(c) = cookie {
            req = req.header(reqwest::header::COOKIE, c);
        }
        req.send().await.map_err(|e| unreachable(e.without_url()))
    }

    async fn post_form(&self, url: &str, body: String, cookie: Option<&str>) -> Result<reqwest::Response, CloudError> {
        if !self.endpoints.allowed(url) {
            return Err(CloudError::Unreachable("Xiaomi pointed somewhere else".into()));
        }
        let mut req = self
            .http
            .post(url)
            .header(reqwest::header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(body);
        if let Some(c) = cookie {
            req = req.header(reqwest::header::COOKIE, c);
        }
        req.send().await.map_err(|e| unreachable(e.without_url()))
    }

    async fn text(resp: reqwest::Response) -> Result<String, CloudError> {
        resp.text().await.map_err(|e| unreachable(e.without_url()))
    }

    /// Logs in with the account's user (email, phone or id) and password.
    pub async fn login(&self, user: &str, password: &str) -> Result<Login, CloudError> {
        let account = &self.endpoints.account;
        let first = self.get(&format!("{account}/pass/serviceLogin?_json=true&sid={SID}"), None).await?;
        let v1 = login_json(&Self::text(first).await?)?;
        let hash = crypto::password_hash(password);
        let body = form(&[
            ("_json", "true"),
            ("hash", &hash),
            ("sid", &s(&v1, "sid")),
            ("callback", &s(&v1, "callback")),
            ("_sign", &s(&v1, "_sign")),
            ("qs", &s(&v1, "qs")),
            ("user", user),
        ]);
        let cookie = format!("deviceId={}", self.device_id);
        let resp = self
            .post_form(&format!("{account}/pass/serviceLoginAuth2"), body, Some(&cookie))
            .await?;
        let v2 = login_json(&Self::text(resp).await?)?;
        if !s(&v2, "captchaURL").is_empty() {
            return Err(CloudError::Captcha);
        }
        let notification = s(&v2, "notificationUrl");
        if !notification.is_empty() {
            return self.start_code(&notification).await.map(Login::Code);
        }
        let location = s(&v2, "location");
        if location.is_empty() {
            debug!(code = %v2.get("code").cloned().unwrap_or_default(), "xiaomi: login refused");
            return Err(CloudError::Refused);
        }
        let ssecurity = STANDARD.decode(s(&v2, "ssecurity")).unwrap_or_default();
        self.finish(&location, ssecurity, s(&v2, "passToken")).await.map(Login::Session)
    }

    /// Asks Xiaomi to send the code (by email or text, as the account says).
    async fn start_code(&self, notification: &str) -> Result<Verify, CloudError> {
        let list = notification.replace("/fe/service/identity/authStart", "/identity/list");
        let resp = self.get(&list, None).await?;
        let identity_session = set_cookies(&resp)
            .into_iter()
            .find(|(k, _)| k == "identity_session")
            .map(|(_, v)| v)
            .unwrap_or_default();
        let v1 = login_json(&Self::text(resp).await?)?;
        let flag = v1.get("flag").and_then(Value::as_i64).unwrap_or_default().to_string();
        let name = verify_name(&flag);
        let cookie = format!("identity_session={identity_session}");
        let account = &self.endpoints.account;
        let resp = self
            .get(
                &format!("{account}/identity/auth/verify{name}?_flag={flag}&_json=true"),
                Some(&cookie),
            )
            .await?;
        let v2 = login_json(&Self::text(resp).await?)?;
        let to = [s(&v2, "maskedEmail"), s(&v2, "maskedPhone")]
            .into_iter()
            .find(|m| !m.is_empty())
            .unwrap_or_else(|| "your email or phone".into());
        let resp = self
            .post_form(
                &format!("{account}/identity/auth/send{name}Ticket"),
                form(&[("_json", "true"), ("icode", ""), ("retry", "0")]),
                Some(&cookie),
            )
            .await?;
        let v3 = login_json(&Self::text(resp).await?)?;
        if !s(&v3, "captchaURL").is_empty() {
            return Err(CloudError::Captcha);
        }
        if v3.get("code").and_then(Value::as_i64).unwrap_or_default() != 0 {
            return Err(CloudError::Unreachable("Xiaomi didn't send a code".into()));
        }
        Ok(Verify {
            flag,
            identity_session,
            to,
        })
    }

    /// Finishes a code check with the code the owner got. A wrong code asks
    /// for one again.
    pub async fn verify(&self, v: &Verify, code: &str) -> Result<Session, CloudError> {
        let name = verify_name(&v.flag);
        let account = &self.endpoints.account;
        let query = form(&[("_flag", &v.flag), ("ticket", code), ("trust", "false"), ("_json", "true")]);
        let cookie = format!("identity_session={}", v.identity_session);
        let resp = self
            .post_form(
                &format!("{account}/identity/auth/verify{name}?{query}"),
                String::new(),
                Some(&cookie),
            )
            .await?;
        let v1 = login_json(&Self::text(resp).await?)?;
        let location = s(&v1, "location");
        if location.is_empty() {
            return Err(CloudError::CodeNeeded(v.to.clone()));
        }
        self.finish(&location, Vec::new(), String::new()).await
    }

    /// Logs in again with a session's pass token, without the password.
    pub async fn renew(&self, old: &Session) -> Result<Session, CloudError> {
        let account = &self.endpoints.account;
        let cookie = format!("userId={}; passToken={}", old.user_id, old.pass_token);
        let resp = self
            .get(&format!("{account}/pass/serviceLogin?_json=true&sid={SID}"), Some(&cookie))
            .await?;
        let v1 = login_json(&Self::text(resp).await?)?;
        let location = s(&v1, "location");
        if location.is_empty() || s(&v1, "ssecurity").is_empty() {
            return Err(CloudError::Expired);
        }
        let ssecurity = STANDARD.decode(s(&v1, "ssecurity")).unwrap_or_default();
        let token = Some(s(&v1, "passToken"))
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| old.pass_token.clone());
        self.finish(&location, ssecurity, token).await
    }

    /// Follows the login's `location` and its redirects, keeping the
    /// cookies and `ssecurity` they carry.
    async fn finish(&self, location: &str, mut ssecurity: Vec<u8>, mut pass_token: String) -> Result<Session, CloudError> {
        let (mut user_id, mut c_user_id, mut service_token) = (String::new(), String::new(), String::new());
        let mut url = location.to_string();
        for _ in 0..10 {
            let resp = self.get(&url, None).await?;
            for (k, v) in set_cookies(&resp) {
                match k.as_str() {
                    "userId" => user_id = v,
                    "cUserId" => c_user_id = v,
                    "serviceToken" => service_token = v,
                    "passToken" => pass_token = v,
                    _ => {}
                }
            }
            if let Some(p) = resp.headers().get("Extension-Pragma").and_then(|h| h.to_str().ok())
                && let Ok(v) = serde_json::from_str::<Value>(p)
                && let Ok(sec) = STANDARD.decode(s(&v, "ssecurity"))
                && !sec.is_empty()
            {
                ssecurity = sec;
            }
            if !resp.status().is_redirection() {
                break;
            }
            let Some(next) = resp.headers().get(reqwest::header::LOCATION).and_then(|h| h.to_str().ok()) else {
                break;
            };
            url = resp.url().join(next).map_err(unreachable)?.to_string();
        }
        if service_token.is_empty() || user_id.is_empty() || ssecurity.is_empty() {
            return Err(CloudError::Unreachable("Xiaomi's login didn't finish".into()));
        }
        Ok(Session {
            user_id,
            c_user_id,
            service_token,
            ssecurity,
            pass_token,
        })
    }

    /// One API request in `region`: `path` such as `/v2/home/device_list_page`,
    /// `params` the JSON it takes. The answer's `result`.
    pub async fn request(&self, session: &Session, region: &str, path: &str, params: &str) -> Result<Value, CloudError> {
        let mut nonce = rand::random::<[u8; 12]>();
        let minutes = (std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
            / 60) as u32;
        nonce[8..].copy_from_slice(&minutes.to_be_bytes());
        let signed = crypto::signed_nonce(&session.ssecurity, &nonce);
        let hash = crypto::signature("POST", path, params, None, &signed);
        let data = STANDARD.encode(crypto::rc4_drop1024(&signed, params.as_bytes()));
        let hash = STANDARD.encode(crypto::rc4_drop1024(&signed, hash.as_bytes()));
        let signature = crypto::signature("POST", path, &data, Some(&hash), &signed);
        let body = form(&[
            ("data", &data),
            ("rc4_hash__", &hash),
            ("signature", &signature),
            ("_nonce", &STANDARD.encode(nonce)),
        ]);
        let url = format!("{}{path}", self.endpoints.api_base(region));
        let resp = self.post_form(&url, body, Some(&session.cookies())).await?;
        match resp.status().as_u16() {
            200 => {}
            401 | 403 => return Err(CloudError::Expired),
            code => return Err(CloudError::Unreachable(format!("Xiaomi's API answered {code}"))),
        }
        let text = Self::text(resp).await?;
        let plain = STANDARD
            .decode(text.trim())
            .map(|c| crypto::rc4_drop1024(&signed, &c))
            .map_err(|_| CloudError::Unreachable("Xiaomi's API answered something else".into()))?;
        let v: Value =
            serde_json::from_slice(&plain).map_err(|_| CloudError::Unreachable("Xiaomi's API answered something else".into()))?;
        match v.get("code").and_then(Value::as_i64) {
            Some(0) => Ok(v.get("result").cloned().unwrap_or(Value::Null)),
            // 3: "auth err", the session's token expired.
            Some(3) => Err(CloudError::Expired),
            _ => {
                let message = s(&v, "message");
                if message.contains("no available vendor support") {
                    return Err(CloudError::Unsupported(
                        "this camera speaks Xiaomi's older protocol, which Camstead doesn't yet".into(),
                    ));
                }
                Err(CloudError::Unreachable(format!("Xiaomi's API refused {path}: {message}")))
            }
        }
    }
}

fn verify_name(flag: &str) -> &'static str {
    match flag {
        "4" => "Phone",
        _ => "Email",
    }
}

/// One device of the account's, as `device_list_page` lists it.
#[derive(Clone, PartialEq, Eq)]
pub struct Device {
    pub did: String,
    pub name: String,
    pub model: String,
    pub local_ip: String,
}

impl fmt::Debug for Device {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Device")
            .field("model", &self.model)
            .field("local_ip", &self.local_ip)
            .finish_non_exhaustive()
    }
}

impl Device {
    /// A camera, a doorbell or a feeder with one (go2rtc's `HasCamera`).
    pub fn has_camera(&self) -> bool {
        self.model.contains(".camera.") || self.model.contains(".cateye.") || self.model.contains(".feeder.")
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        Some(Self {
            did: v.get("did")?.as_str()?.to_string(),
            name: s(v, "name"),
            model: s(v, "model"),
            local_ip: s(v, "localip"),
        })
    }
}

/// What `miss_get_vendor` answered for one connection.
#[derive(Clone)]
pub struct Vendor {
    /// 1 TUTK, 3 Agora, 4 CS2, 6 MTP.
    pub id: u8,
    /// The camera's public key (hex) and the cloud's signature over ours.
    pub device_public: String,
    pub sign: String,
    /// TUTK's: the camera's UID (`vendor_params.p2p_id`, go2rtc's
    /// `getMissURL`); empty for the others.
    pub uid: String,
}

impl std::fmt::Debug for Vendor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The signature and the UID reach the camera only.
        f.debug_struct("Vendor").field("id", &self.id).finish_non_exhaustive()
    }
}

impl Vendor {
    pub fn from_json(v: &Value) -> Option<Self> {
        let vendor = v.get("vendor")?;
        Some(Self {
            id: u8::try_from(vendor.get("vendor")?.as_u64()?).ok()?,
            device_public: s(v, "public_key"),
            sign: s(v, "sign"),
            uid: vendor
                .get("vendor_params")
                .and_then(|p| p.get("p2p_id"))
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or_default()
                .to_string(),
        })
    }

    pub fn name(&self) -> &'static str {
        match self.id {
            1 => "TUTK",
            3 => "Agora",
            4 => "CS2",
            6 => "MTP",
            _ => "unknown",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_bases_and_allowed_hosts() {
        let x = Endpoints::xiaomi();
        assert_eq!(x.api_base("cn"), "https://api.io.mi.com/app");
        assert_eq!(x.api_base("de"), "https://de.api.io.mi.com/app");
        assert!(x.allowed("https://account.xiaomi.com/identity/list"));
        assert!(x.allowed("https://sts.api.io.mi.com/sts?x=1"));
        assert!(!x.allowed("http://sts.api.io.mi.com/sts"));
        assert!(!x.allowed("https://evil.example.com/xiaomi.com"));
        assert!(!x.allowed("https://xiaomi.com.evil.example/"));
        let f = Endpoints::at("http://127.0.0.1:9999/", 5000);
        assert_eq!(f.api_base("de"), "http://127.0.0.1:9999/de/app");
        assert!(f.allowed("http://127.0.0.1:9999/sts"));
        assert!(!f.allowed("https://account.xiaomi.com/"));
    }

    #[test]
    fn devices_and_vendors_parse() {
        let d = Device::from_json(&serde_json::json!({"did":"1","name":"Hall","model":"chuangmi.camera.046c04","localip":"192.0.2.5"}))
            .unwrap();
        assert!(d.has_camera());
        assert!(!format!("{d:?}").contains("Hall"));
        let v = Vendor::from_json(&serde_json::json!({"vendor":{"vendor":4,"vendor_params":{}},"public_key":"aa","sign":"bb"})).unwrap();
        assert_eq!((v.id, v.name()), (4, "CS2"));
        assert!(Vendor::from_json(&serde_json::json!({"public_key":"aa"})).is_none());
        assert_eq!(
            format!(
                "{:?}",
                Session {
                    user_id: "u".into(),
                    c_user_id: "c".into(),
                    service_token: "secret-token".into(),
                    ssecurity: vec![1],
                    pass_token: "p".into()
                }
            ),
            "Session(<redacted>)"
        );
    }
}
