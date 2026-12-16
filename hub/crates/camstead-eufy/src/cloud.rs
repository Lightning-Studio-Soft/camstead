//! eufy's account API (the "Mega" cloud), ported from eufy-sdk's
//! `transport/http/mega-client.ts`, `passport.ts` and `core/crypto.ts`
//! (Apache-2.0; see `NOTICE`): only what connecting a camera needs (ADR
//! 0060 §2): the login (with its code check), the account's devices, and
//! the station's cipher key that unlocks its P2P level 2. Nothing else is
//! asked, nothing of the hub's is sent. The token and keys stay in memory.
//!
//! Every call is `algo_ecdh`: a P-256 key exchange per host, then bodies
//! as `base64(IV ‖ AES-128-CBC)` under the shared key and an HMAC
//! signature over the time, a nonce and the body.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use tokio::sync::Mutex;
use tracing::debug;

use crate::crypto;

/// eufy's envelope codes this client acts on.
mod code {
    pub const SIGNATURE_INVALID: i64 = 4416;
    pub const PROBE_RETRY: i64 = 10000;
    pub const IDENTITY_KEY_STALE: i64 = 4404;
    pub const CAPTCHA_REQUIRED: i64 = 100032;
    pub const CAPTCHA_WRONG: i64 = 100033;
}

/// Where eufy is: its hosts, or one base URL for every host (tests and the
/// `qa` feature's fakes), and the P2P port stations answer lookups on.
#[derive(Clone)]
pub struct Endpoints {
    base: Option<String>,
    pub p2p_port: u16,
    /// Each request's limit (ADR 0060 §5).
    pub timeout: Duration,
    /// The server key the login password is encrypted for (65 bytes).
    login_key: Vec<u8>,
}

impl std::fmt::Debug for Endpoints {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Endpoints")
            .field("base", &self.base)
            .field("p2p_port", &self.p2p_port)
            .finish()
    }
}

/// The fakes' login key (a test key, not eufy's): its scalar.
#[cfg(any(test, feature = "fake", feature = "qa"))]
pub const TEST_LOGIN_SCALAR: [u8; 32] = [0x2a; 32];

impl Endpoints {
    /// eufy's own hosts.
    pub fn eufy() -> Self {
        Self {
            base: None,
            p2p_port: 32108,
            timeout: Duration::from_secs(10),
            login_key: hex::decode(crypto::SERVER_STATIC_PUBLIC_KEY_HEX).expect("a hex key"),
        }
    }

    /// Every host at `base` (`http://127.0.0.1:…`), stations on `p2p_port`,
    /// the fakes' login key: tests, and QA builds.
    #[cfg(any(test, feature = "fake", feature = "qa"))]
    pub fn local(base: &str, p2p_port: u16) -> Self {
        let key = p256::SecretKey::from_slice(&TEST_LOGIN_SCALAR).expect("a test key");
        Self {
            base: Some(base.trim_end_matches('/').to_string()),
            p2p_port,
            timeout: Duration::from_secs(3),
            login_key: crypto::ec_public(&key),
        }
    }

    /// The `qa` feature: the fakes named by `CAMSTEAD_QA_EUFY_CLOUD` (and
    /// `CAMSTEAD_QA_EUFY_P2P_PORT`), else eufy's.
    pub fn from_env() -> Self {
        #[cfg(feature = "qa")]
        if let Ok(base) = std::env::var("CAMSTEAD_QA_EUFY_CLOUD") {
            let port = std::env::var("CAMSTEAD_QA_EUFY_P2P_PORT")
                .ok()
                .and_then(|p| p.parse().ok())
                .unwrap_or(32108);
            let mut e = Self::local(&base, port);
            e.timeout = Duration::from_secs(10);
            return e;
        }
        Self::eufy()
    }

    fn url(&self, host: &str, path: &str) -> String {
        match &self.base {
            Some(b) => format!("{b}{path}"),
            None => format!("https://{host}{path}"),
        }
    }
}

/// Why the cloud didn't answer as hoped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CloudError {
    /// The login was refused (the password, or the account locked).
    Refused,
    /// eufy sent a code (to this masked address): add again with it.
    Code(String),
    /// eufy wants a captcha solved.
    Captcha,
    /// eufy's servers didn't answer, or not as expected.
    Down(String),
}

#[derive(Clone)]
struct SessionKey {
    ident: String,
    /// The shared secret's first 32 hex characters.
    share: String,
}

#[derive(Clone)]
struct Auth {
    user_id: String,
    account_user_id: String,
    token: String,
}

#[derive(Default)]
struct State {
    region: Option<String>,
    kx_host: Option<String>,
    mega: Option<SessionKey>,
    /// The `*.eufylife.com` host's own key.
    life: Option<SessionKey>,
    auth: Option<Auth>,
    /// A login waiting for the code eufy sent, and when it began.
    pending: Option<(Instant, Auth)>,
    /// `(station, cipher id)` → the cipher's ECC private key (hex).
    ciphers: HashMap<(String, u16), String>,
}

/// One eufy account: its login, token and keys, in memory only, shared by
/// its cameras.
pub struct Account {
    email: String,
    password: String,
    country: String,
    endpoints: Endpoints,
    http: reqwest::Client,
    openudid: String,
    phone: &'static str,
    state: Mutex<State>,
}

impl std::fmt::Debug for Account {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Account").field("country", &self.country).finish_non_exhaustive()
    }
}

/// How long a login waits for its code.
const PENDING_FOR: Duration = Duration::from_secs(10 * 60);

/// The response envelope.
struct Envelope {
    status: u16,
    code: Option<i64>,
    msg: String,
    data: Value,
}

impl Account {
    pub fn new(email: &str, password: &str, country: &str, endpoints: Endpoints) -> Self {
        let openudid = crypto::md5_hex(&format!("eufy-mega:{email}"))[..16].to_string();
        const PHONES: [&str; 5] = ["Pixel 8", "Pixel 7", "SM-S918B", "SM-G991B", "M2102J20SG"];
        let phone = PHONES[usize::from(openudid.as_bytes()[0]) % PHONES.len()];
        let http = camstead_cloudkeys::http::client(endpoints.timeout);
        Self {
            email: email.trim().to_string(),
            password: password.to_string(),
            country: country.trim().to_uppercase(),
            endpoints,
            http,
            openudid,
            phone,
            state: Mutex::new(State::default()),
        }
    }

    pub fn email(&self) -> &str {
        &self.email
    }

    pub fn password(&self) -> &str {
        &self.password
    }

    pub fn country(&self) -> &str {
        &self.country
    }

    /// The logged-in user's id (the live start's account id when a device
    /// names no admin).
    pub async fn user_id(&self) -> Option<String> {
        self.state.lock().await.auth.as_ref().map(|a| a.user_id.clone())
    }

    /// `text` without this account's secrets.
    pub fn scrub(&self, text: &str) -> String {
        camstead_cloudkeys::redact::scrub(text, &[&self.password, &self.email], 300)
    }

    fn down(&self, what: &str, e: impl std::fmt::Display) -> CloudError {
        CloudError::Down(self.scrub(&format!("{what}: {e}")))
    }

    fn base_headers(&self) -> Vec<(&'static str, String)> {
        let v = "6.0.41_26142".to_string();
        let c = self.country.clone();
        vec![
            ("app-name", "eufy_mega".into()),
            ("app-version", v.clone()),
            ("app_version", v),
            ("os-type", "android".into()),
            ("os_type", "android".into()),
            ("os-version", "36".into()),
            ("os_version", "36".into()),
            ("phone-model", self.phone.into()),
            ("phone_model", self.phone.into()),
            ("model-type", "PHONE".into()),
            ("country", c.clone()),
            ("ab_code", c),
            ("openudid", self.openudid.clone()),
            ("language", "en".into()),
            ("test-flag", "false".into()),
            ("user-agent", "ktor-client".into()),
            ("accept", "application/json".into()),
        ]
    }

    fn auth_headers(auth: &Auth) -> Vec<(&'static str, String)> {
        vec![
            ("x-auth-token", auth.token.clone()),
            ("authorization", auth.token.clone()),
            ("gtoken", crypto::md5_hex(&auth.account_user_id)),
        ]
    }

    async fn post(&self, url: &str, body: String, headers: Vec<(&'static str, String)>) -> Result<Envelope, CloudError> {
        let mut req = self.http.post(url).body(body);
        for (k, v) in headers {
            req = req.header(k, v);
        }
        let res = req.send().await.map_err(|e| self.down("eufy", e.without_url()))?;
        let status = res.status().as_u16();
        if status >= 500 {
            return Err(CloudError::Down(format!("eufy answered HTTP {status}")));
        }
        let text = res.text().await.map_err(|e| self.down("eufy", e.without_url()))?;
        let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        Ok(Envelope {
            status,
            code: v.get("code").and_then(Value::as_i64),
            msg: v.get("msg").and_then(Value::as_str).unwrap_or_default().to_string(),
            data: v.get("data").cloned().unwrap_or(Value::Null),
        })
    }

    fn region(state: &State) -> String {
        state.region.clone().unwrap_or_else(|| "us-pr".into())
    }

    /// Step 1: the account's region shard, from its country.
    async fn estimate_domain(&self, state: &mut State) -> Result<(), CloudError> {
        if state.region.is_some() {
            return Ok(());
        }
        let mut h = self.base_headers();
        h.push(("content-type", "application/json".into()));
        let body = json!({"ab": self.country.to_lowercase(), "mode": 1}).to_string();
        let env = self
            .post(&self.endpoints.url("mega-us-pr.eufy.com", "/passport/estimate_domain"), body, h)
            .await?;
        let blob = env.data.to_string();
        let domain = ["domain", "host"]
            .iter()
            .find_map(|k| env.data.get(*k).and_then(Value::as_str))
            .unwrap_or_default()
            .to_string();
        state.region = Some(if blob.contains("-eu-") { "eu-pr".into() } else { "us-pr".into() });
        if !domain.is_empty() && !domain.starts_with("mega-") && !domain.contains('/') {
            state.kx_host = Some(domain);
        }
        Ok(())
    }

    /// A key exchange with a host: `life` for `*.eufylife.com`.
    async fn exchange(&self, host: &str, life: bool, auth: Option<&Auth>) -> Result<SessionKey, CloudError> {
        let local_hex = if life {
            crypto::LIFE_LOCAL_KEY_HEX
        } else {
            crypto::MEGA_LOCAL_KEY_HEX
        };
        let local = hex::decode(local_hex).expect("hex");
        let ours = crypto::new_ec_key();
        let pub_hex = hex::encode(crypto::ec_public(&ours));
        let iv: [u8; 16] = rand::random();
        let mut enc = iv.to_vec();
        enc.extend(crypto::cbc_encrypt(&local, &iv, pub_hex.as_bytes()).map_err(|e| self.down("key exchange", e))?);
        let enc = STANDARD.encode(enc);
        let ts = unix_secs().to_string();
        let once = hex::encode(rand::random::<[u8; 16]>());
        let ident = hex::encode(rand::random::<[u8; 16]>());
        let sig = hex::encode(crypto::hmac_sha256(local_hex.as_bytes(), format!("{ts}+{once}+{enc}").as_bytes()));
        let mut h = self.base_headers();
        h.extend([
            ("x-encryption-info", "algo_ecdh".to_string()),
            ("x-replay-info", "replay".into()),
            ("x-key-ident", ident.clone()),
            ("x-request-ts", ts),
            ("x-request-once", once),
            ("x-signature", sig),
            ("content-type", "application/json".into()),
        ]);
        if let Some(a) = auth {
            h.extend(Self::auth_headers(a));
        }
        let path = if life {
            "/v3/openapi/oauth/key/exchange"
        } else {
            "/openapi/oauth/key/exchange"
        };
        let env = self
            .post(&self.endpoints.url(host, path), json!({"client_public_key": enc}).to_string(), h)
            .await?;
        let server = env
            .data
            .get("server_public_key")
            .and_then(Value::as_str)
            .filter(|_| env.status == 200 && env.code == Some(0))
            .ok_or_else(|| CloudError::Down(format!("key exchange answered {}/{:?}", env.status, env.code)))?;
        let blob = STANDARD.decode(server).map_err(|e| self.down("key exchange", e))?;
        if blob.len() < 32 {
            return Err(CloudError::Down("key exchange: a short key".into()));
        }
        let iv: [u8; 16] = blob[..16].try_into().expect("16");
        let server_hex = crypto::cbc_decrypt(&local, &iv, &blob[16..]).map_err(|e| self.down("key exchange", e))?;
        let server_pub = hex::decode(String::from_utf8_lossy(&server_hex).trim()).map_err(|e| self.down("key exchange", e))?;
        let shared = crypto::ecdh(&ours, &server_pub).map_err(|e| self.down("key exchange", e))?;
        Ok(SessionKey {
            ident,
            share: hex::encode(shared)[..32].to_string(),
        })
    }

    async fn mega_key(&self, state: &mut State) -> Result<SessionKey, CloudError> {
        if let Some(k) = &state.mega {
            return Ok(k.clone());
        }
        let host = state
            .kx_host
            .clone()
            .unwrap_or_else(|| format!("app-openapi-{}.eufy.com", Self::region(state)));
        let auth = state.auth.clone().or_else(|| state.pending.as_ref().map(|(_, a)| a.clone()));
        let k = self.exchange(&host, false, auth.as_ref()).await?;
        state.mega = Some(k.clone());
        Ok(k)
    }

    fn life_host(state: &State) -> String {
        match Self::region(state).split('-').next().unwrap_or("us") {
            "us" => "security-app.eufylife.com".into(),
            shard => format!("security-app-{shard}.eufylife.com"),
        }
    }

    /// A signed, encrypted POST; its decrypted `data` when the envelope's
    /// code is 0, else the envelope.
    async fn signed(
        &self,
        host: &str,
        path: &str,
        body: &Value,
        key: &SessionKey,
        auth: Option<&Auth>,
    ) -> Result<Result<Value, Envelope>, CloudError> {
        let aes = hex::decode(&key.share).map_err(|e| self.down("eufy", e))?;
        let iv: [u8; 16] = rand::random();
        let mut enc = iv.to_vec();
        enc.extend(crypto::cbc_encrypt(&aes, &iv, body.to_string().as_bytes()).map_err(|e| self.down("eufy", e))?);
        let enc = STANDARD.encode(enc);
        let text_first = path.contains("/passport/") || host.contains(".eufylife.com");
        let order = if text_first {
            ["text/plain", "application/json"]
        } else {
            ["application/json", "text/plain"]
        };
        let mut last = None;
        for content_type in order {
            let ts = unix_secs().to_string();
            let once = hex::encode(rand::random::<[u8; 16]>());
            let sig = hex::encode(crypto::hmac_sha256(key.share.as_bytes(), format!("{ts}+{once}+{enc}").as_bytes()));
            let mut h = self.base_headers();
            h.extend([
                ("content-type", content_type.to_string()),
                ("x-encryption-info", "algo_ecdh".into()),
                ("x-key-ident", key.ident.clone()),
                ("x-request-ts", ts),
                ("x-request-once", once),
                ("x-signature", sig),
                ("x-replay-info", "replay".into()),
            ]);
            if let Some(a) = auth {
                h.extend(Self::auth_headers(a));
            }
            let env = self.post(&self.endpoints.url(host, path), enc.clone(), h).await?;
            if env.status == 200 && env.code == Some(0) {
                return Ok(Ok(match &env.data {
                    Value::String(s) if !s.is_empty() => {
                        let raw = STANDARD.decode(s).map_err(|e| self.down("eufy", e))?;
                        if raw.len() < 32 {
                            return Err(CloudError::Down("eufy: a short answer".into()));
                        }
                        let iv: [u8; 16] = raw[..16].try_into().expect("16");
                        let plain = crypto::cbc_decrypt(&aes, &iv, &raw[16..]).map_err(|e| self.down("eufy", e))?;
                        serde_json::from_slice(&plain).unwrap_or(Value::String(String::from_utf8_lossy(&plain).into()))
                    }
                    other => other.clone(),
                }));
            }
            let retry = (env.status == 403 && env.code == Some(code::SIGNATURE_INVALID))
                || env.code == Some(code::PROBE_RETRY)
                || env.status == 400;
            last = Some(env);
            if !retry {
                break;
            }
        }
        Ok(Err(last.expect("one try")))
    }

    /// Logs in unless a token is held. With `code`: the code eufy sent for
    /// the login waiting for it.
    pub async fn login(&self, code: Option<&str>) -> Result<(), CloudError> {
        let mut state = self.state.lock().await;
        if state.auth.is_some() {
            return Ok(());
        }
        if state.pending.as_ref().is_some_and(|(at, _)| at.elapsed() > PENDING_FOR) {
            state.pending = None;
        }
        self.estimate_domain(&mut state).await?;
        let key = self.mega_key(&mut state).await?;
        let host = format!("app-passport-{}.eufy.com", Self::region(&state));
        // The password, encrypted for eufy's server key.
        let ours = crypto::new_ec_key();
        let shared = crypto::ecdh(&ours, &self.endpoints.login_key).map_err(|e| self.down("login", e))?;
        let iv: [u8; 16] = shared[..16].try_into().expect("16");
        let password = STANDARD.encode(crypto::cbc_encrypt(&shared, &iv, self.password.as_bytes()).map_err(|e| self.down("login", e))?);
        let mut body = json!({
            "email": self.email,
            "password": password,
            "ab": self.country,
            "client_secret_info": {"public_key": hex::encode(crypto::ec_public(&ours))},
        });
        let pending = state.pending.as_ref().map(|(_, a)| a.clone());
        let verifying = code.is_some() && pending.is_some();
        if let (Some(c), true) = (code, verifying) {
            body["verify_code"] = json!(c);
            body["login_id"] = json!("");
        } else {
            for k in ["answer", "captcha_id", "verify_code", "login_id"] {
                body[k] = json!("");
            }
        }
        let auth = if verifying { pending.as_ref() } else { None };
        let reply = match self.signed(&host, "/passport/login", &body, &key, auth).await? {
            Ok(v) => v,
            Err(env) if matches!(env.code, Some(code::CAPTCHA_REQUIRED | code::CAPTCHA_WRONG)) => return Err(CloudError::Captcha),
            // A wrong code: ask for it again (the login still waits for one).
            Err(_) if verifying => return Err(CloudError::Code(camstead_cloudkeys::policy::mask(&self.email))),
            Err(env) => {
                debug!(status = env.status, code = ?env.code, "eufy refused the login: {}", self.scrub(&env.msg));
                return Err(CloudError::Refused);
            }
        };
        let id = |k: &str| reply.get(k).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string);
        let (Some(user_id), Some(token)) = (id("ap_cloud_user_id").or_else(|| id("user_id")), id("auth_token")) else {
            return Err(CloudError::Down("the login gave no session".into()));
        };
        let new = Auth {
            account_user_id: id("user_id").unwrap_or_else(|| user_id.clone()),
            user_id,
            token,
        };
        let two_factor = reply
            .get("fa_info")
            .and_then(|f| f.get("info"))
            .is_some_and(|i| !i.is_null() && i.as_str() != Some(""));
        if two_factor && !verifying {
            // The code goes out with the login's own (limited) token, and
            // the next login with the code carries it too.
            let mega = format!("app-push-{}.eufy.com", Self::region(&state));
            let send = json!({"biz_type": 1004, "message_type": 2, "transaction": unix_millis().to_string()});
            match self.signed(&mega, "/app/sendmsg/verify_code", &send, &key, Some(&new)).await? {
                Ok(_) => {}
                Err(env) => return Err(CloudError::Down(format!("sending the code answered {:?}", env.code))),
            }
            state.pending = Some((Instant::now(), new));
            return Err(CloudError::Code(camstead_cloudkeys::policy::mask(&self.email)));
        }
        state.pending = None;
        state.auth = Some(new);
        // A key exchange with the token, so the key is bound to the user.
        state.mega = None;
        state.life = None;
        self.mega_key(&mut state).await?;
        Ok(())
    }

    /// An authenticated call; a token eufy no longer takes is dropped and
    /// the login made once more.
    async fn call(&self, host_of: impl Fn(&State) -> String, path: &str, body: Value, life: bool) -> Result<Value, CloudError> {
        for attempt in 0..2 {
            self.login(None).await?;
            let mut state = self.state.lock().await;
            let auth = state.auth.clone().ok_or(CloudError::Refused)?;
            let host = host_of(&state);
            let key = if life {
                match &state.life {
                    Some(k) => k.clone(),
                    None => {
                        let k = self.exchange(&host, true, Some(&auth)).await?;
                        state.life = Some(k.clone());
                        k
                    }
                }
            } else {
                self.mega_key(&mut state).await?
            };
            match self.signed(&host, path, &body, &key, Some(&auth)).await? {
                Ok(v) => return Ok(v),
                Err(env) => {
                    let stale = env.code == Some(code::IDENTITY_KEY_STALE) || env.status == 401;
                    if stale && attempt == 0 {
                        if env.status == 401 {
                            state.auth = None;
                        }
                        state.mega = None;
                        state.life = None;
                        continue;
                    }
                    return Err(CloudError::Down(format!("{path} answered {}/{:?}", env.status, env.code)));
                }
            }
        }
        Err(CloudError::Down(format!("{path}: no answer")))
    }

    /// Every device of the account (its houses' lists merged by serial).
    pub async fn devices(&self) -> Result<Vec<Value>, CloudError> {
        let house = |s: &State| format!("app-house-{}.eufy.com", Self::region(s));
        let mut bodies = vec![json!({})];
        if let Ok(h) = self.call(house, "/app/house/get_house_list", json!({}), false).await {
            for id in h.get("house_infos").and_then(Value::as_array).into_iter().flatten() {
                if let Some(id) = id.get("house_id") {
                    bodies.push(json!({"house_id": id}));
                }
            }
        }
        let mut seen: Vec<Value> = Vec::new();
        for b in bodies {
            let list = self.call(house, "/app/house/get_devs_list", b, false).await?;
            for d in list.get("devices").and_then(Value::as_array).into_iter().flatten() {
                let Some(sn) = d.get("device_sn").and_then(Value::as_str) else {
                    continue;
                };
                if !seen.iter().any(|s| s["device_sn"] == sn) {
                    seen.push(d.clone());
                }
            }
        }
        Ok(seen)
    }

    /// The ECC private key of a station's cipher (from `get_ciphers`, once).
    pub async fn cipher(&self, station_sn: &str, admin_user_id: Option<&str>, cipher_id: u16) -> Result<String, CloudError> {
        let cache = (station_sn.to_string(), cipher_id);
        if let Some(k) = self.state.lock().await.ciphers.get(&cache) {
            return Ok(k.clone());
        }
        let user = match admin_user_id {
            Some(u) => u.to_string(),
            None => self.user_id().await.unwrap_or_default(),
        };
        let body = json!({"cipher_ids": [cipher_id], "user_id": user, "station_sn": station_sn});
        let out = self.call(Self::life_host, "/v3/app/cipher/get_ciphers", body, true).await?;
        let list = if out.is_array() {
            out
        } else {
            out.get("ciphers").or_else(|| out.get("data")).cloned().unwrap_or(Value::Null)
        };
        let items = list.as_array().cloned().unwrap_or_default();
        let ecc = items
            .iter()
            .find(|c| c.get("cipher_id").and_then(Value::as_u64) == Some(u64::from(cipher_id)))
            .or_else(|| items.first())
            .and_then(|c| c.get("ecc_private_key").and_then(Value::as_str))
            .map(str::to_string)
            .ok_or_else(|| CloudError::Down("no key for the station's cipher".into()))?;
        self.state.lock().await.ciphers.insert(cache, ecc.clone());
        Ok(ecc)
    }

    /// Whether a token is held (no network).
    pub async fn logged_in(&self) -> bool {
        self.state.lock().await.auth.is_some()
    }
}

fn unix_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn unix_millis() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis())
}
