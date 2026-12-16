//! A Tapo device's local API on HTTPS 443 (pytapo, MIT): `POST /` logs in,
//! `POST /stok=<token>/ds` carries requests, always as `multipleRequest`.
//! The user is `admin`, the password the owner's TP-Link (cloud) password.
//!
//! Three logins, by firmware age; which one a device takes is asked once
//! (`login` with `sub_method: discover`) and kept with the camera:
//!
//! - **plain**: the password's MD5 (upper-case hex) as `password`, `hashed`.
//! - **secure** (`encrypt_type` 3): the hub sends a nonce; the camera's
//!   `device_confirm` proves it knows the password's hash, which also tells
//!   whether that's MD5 or SHA-256. A wrong password ends here, before the
//!   hub sends anything made from it. Then `digest_passwd`, and every
//!   request after that goes AES-128-CBC inside `securePassthrough`, with a
//!   sequence number and a `Tapo_tag`.
//! - **tpap** (SPAKE2+, newest firmware): see [`crate::tpap`].
//!
//! A camera behind a hub is reached through the hub's API: requests go
//! inside `controlChild` with its `device_id`. Requests go one at a time,
//! as pytapo sends them.

use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use serde_json::{Value, json};
use tokio::sync::Mutex;
use tracing::{debug, info, warn};

use crate::client::{Error, Guard, Timing, codes, login_key};
use crate::crypto::{Cbc, Hash, nonce, secure};
use crate::tls::{self, Pin};
use crate::tpap;

/// How a device takes its login.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Login {
    Plain,
    Secure,
    Tpap,
}

impl Login {
    pub fn as_str(self) -> &'static str {
        match self {
            Login::Plain => "plain",
            Login::Secure => "secure",
            Login::Tpap => "tpap",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "plain" => Some(Login::Plain),
            "secure" => Some(Login::Secure),
            "tpap" => Some(Login::Tpap),
            _ => None,
        }
    }
}

enum Session {
    Plain {
        stok: String,
    },
    Secure {
        stok: String,
        cipher: Cbc,
        seq: i64,
        cnonce: String,
        hashed: String,
    },
    Tpap(tpap::Session),
}

/// What the hub learnt about a device's login, kept with the camera so a
/// restart sends no login-phase request it doesn't need (each counts
/// towards Tapo's lockout).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Known {
    pub login: Option<Login>,
    /// TPAP: the passcode that worked (0 MD5, 1 SHA-256).
    pub passcode: Option<usize>,
    /// TPAP: how the user name is hashed (`user_hash_type`).
    pub user_hash: Option<i64>,
}

#[derive(Default)]
struct State {
    session: Option<Session>,
    known: Known,
}

/// One device's local API: one session, requests in turn.
pub struct Api {
    host: String,
    port: u16,
    /// The local user: `admin` (the TP-Link password), or a Camera Account.
    user: String,
    password: String,
    key: String,
    http: reqwest::Client,
    pin: Arc<Pin>,
    guard: Arc<Guard>,
    timing: Timing,
    state: Mutex<State>,
}

impl std::fmt::Debug for Api {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Api")
            .field("host", &self.host)
            .field("port", &self.port)
            .finish_non_exhaustive()
    }
}

/// A reply's error code (0 or none: fine).
fn code(v: &Value) -> i64 {
    v["error_code"].as_i64().unwrap_or(0)
}

/// Seconds a device says it blocks logins for, if it says so (pytapo reads
/// `sec_left` in `result.data`, `data` or `error_info`).
pub fn blocked_for(v: &Value) -> Option<u64> {
    [&v["result"]["data"], &v["data"], &v["error_info"]]
        .into_iter()
        .filter_map(|d| d["sec_left"].as_u64())
        .find(|s| *s > 0)
}

impl Api {
    /// `pin`: the certificate learnt when the camera was added (`None`
    /// learns it); `known`: how it logs in, when known.
    pub fn new(
        host: &str,
        port: u16,
        password: &str,
        pin: Option<String>,
        known: Known,
        guard: Arc<Guard>,
        timing: Timing,
    ) -> Result<Self, Error> {
        let pin = Arc::new(Pin::new(pin));
        let config = tls::client_config(Arc::clone(&pin)).map_err(Error::Bad)?;
        let http = reqwest::Client::builder()
            .tls_backend_preconfigured(config)
            .connect_timeout(timing.connect)
            .timeout(timing.request)
            .pool_idle_timeout(Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| Error::Bad(e.to_string()))?;
        Ok(Self {
            host: host.to_string(),
            port,
            user: "admin".into(),
            password: password.to_string(),
            key: login_key(host, password),
            http,
            pin,
            guard,
            timing,
            state: Mutex::new(State { session: None, known }),
        })
    }

    /// Logs in as `user` instead of `admin` (a Camera Account: probes only;
    /// the driver always logs in as `admin`).
    pub fn with_user(mut self, user: &str) -> Self {
        self.user = user.to_string();
        self
    }

    pub fn user(&self) -> &str {
        &self.user
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn password(&self) -> &str {
        &self.password
    }

    /// The certificate pinned (learnt at the first connection).
    pub fn certificate(&self) -> Option<String> {
        self.pin.current()
    }

    /// How it logs in, as far as known.
    pub async fn known(&self) -> Known {
        self.state.lock().await.known
    }

    fn base(&self) -> String {
        if self.host.contains(':') {
            format!("https://[{}]:{}", self.host, self.port)
        } else {
            format!("https://{}:{}", self.host, self.port)
        }
    }

    async fn post(&self, path: &str, body: String, headers: &[(&str, String)]) -> Result<(u16, Vec<u8>), Error> {
        let mut req = self
            .http
            .post(format!("{}{path}", self.base()))
            .header("Referer", self.base())
            .header("Accept", "application/json")
            .header("User-Agent", "Tapo CameraClient Android")
            .header("requestByApp", "true")
            .header("Content-Type", "application/json; charset=UTF-8")
            .body(body);
        for (k, v) in headers {
            req = req.header(*k, v);
        }
        let resp = req.send().await.map_err(|e| self.sent_error(e))?;
        let status = resp.status().as_u16();
        let bytes = resp.bytes().await.map_err(|e| Error::Offline(e.to_string()))?;
        Ok((status, bytes.to_vec()))
    }

    fn sent_error(&self, e: reqwest::Error) -> Error {
        if self.pin.refused() {
            return Error::Bad("the camera's certificate changed".into());
        }
        // Never the URL: it holds the session's token.
        Error::Offline(format!("{}: {}", self.host, e.without_url()))
    }

    async fn post_json(&self, path: &str, body: &Value) -> Result<(u16, Value), Error> {
        let (status, bytes) = self.post(path, body.to_string(), &[]).await?;
        let v = serde_json::from_slice(&bytes).map_err(|_| Error::Bad(format!("{status} without JSON")))?;
        Ok((status, v))
    }

    /// A login-phase request: counted, and its block noted.
    async fn login_step(&self, params: Value) -> Result<(u16, Value), Error> {
        self.guard.sending();
        let (status, v) = self.post_json("/", &json!({ "method": "login", "params": params })).await?;
        if let Some(secs) = blocked_for(&v) {
            self.guard.lock(&self.host, Duration::from_secs(secs));
            warn!(camera = %self.host, "the camera blocks logins for {secs} s (too many wrong ones)");
            return Err(Error::Locked { left_secs: secs });
        }
        Ok((status, v))
    }

    /// Logs in afresh (the guard first).
    async fn login(&self, state: &mut State) -> Result<(), Error> {
        self.guard.check(&self.key, &self.host, self.timing.hold)?;
        if self.password.is_empty() {
            // Never sent: it would only count against the lockout.
            return Err(Error::Refused);
        }
        let result = self.login_with(state).await;
        match &result {
            Ok(()) => self.guard.accepted(&self.key, &self.host),
            Err(Error::Refused) => {
                self.guard.refuse(&self.key);
                warn!(camera = %self.host, "the camera refused the TP-Link password; not trying again for {} min", self.timing.hold.as_secs() / 60);
            }
            Err(_) => {}
        }
        result
    }

    async fn login_with(&self, state: &mut State) -> Result<(), Error> {
        let kind = match state.known.login {
            Some(k) => k,
            None => {
                let (_, v) = self.login_step(json!({ "sub_method": "discover" })).await?;
                let tpap = &v["result"]["tpap"];
                let pake = tpap["pake"].as_array().is_some_and(|p| p.iter().any(|x| x.as_i64() == Some(2)));
                let legacy = code(&v) == codes::SECURE_LOGIN
                    && v["result"]["data"]["encrypt_type"]
                        .as_array()
                        .is_some_and(|t| t.iter().any(|x| x.as_str() == Some("3")));
                if pake {
                    state.known.user_hash = tpap["user_hash_type"].as_i64();
                    Login::Tpap
                } else if legacy {
                    Login::Secure
                } else {
                    // The secure login's first step answers which it is.
                    return self.secure_or_other(state).await;
                }
            }
        };
        match kind {
            Login::Plain => self.plain(state).await,
            Login::Secure => self.secure(state, None).await,
            Login::Tpap => self.tpap(state).await,
        }
    }

    async fn tpap(&self, state: &mut State) -> Result<(), Error> {
        let session = tpap::login_with(self, &self.password, &self.timing, state.known.passcode, state.known.user_hash).await?;
        state.known.passcode = Some(session.passcode);
        state.known.login = Some(Login::Tpap);
        state.session = Some(Session::Tpap(session));
        Ok(())
    }

    /// The device didn't say: the secure login's first step tells (its
    /// answer is used, not sent again), else the plain login.
    async fn secure_or_other(&self, state: &mut State) -> Result<(), Error> {
        let cnonce = nonce(8);
        let (_, v) = self
            .login_step(json!({ "cnonce": cnonce, "encrypt_type": "3", "username": self.user }))
            .await?;
        match code(&v) {
            codes::SECURE_LOGIN if v["result"]["data"]["nonce"].is_string() => self.secure(state, Some((cnonce, v))).await,
            codes::NEEDS_TPAP => self.tpap(state).await,
            _ => self.plain(state).await,
        }
    }

    async fn plain(&self, state: &mut State) -> Result<(), Error> {
        let (status, v) = self
            .login_step(json!({ "hashed": true, "password": Hash::Md5.of(&self.password), "username": self.user }))
            .await?;
        let stok = v["result"]["stok"].as_str().filter(|_| code(&v) == 0);
        match stok {
            Some(stok) => {
                state.session = Some(Session::Plain { stok: stok.to_string() });
                state.known.login = Some(Login::Plain);
                debug!(camera = %self.host, "logged in (plain)");
                Ok(())
            }
            None if status == 401
                || [codes::BAD_LOGIN, codes::INVALID_STOK].contains(&code(&v))
                || v["result"]["data"]["code"].as_i64() == Some(codes::BAD_LOGIN) =>
            {
                Err(Error::Refused)
            }
            None => Err(Error::Declined(code(&v))),
        }
    }

    /// The secure login; `first`: its first step's answer, already asked.
    async fn secure(&self, state: &mut State, first: Option<(String, Value)>) -> Result<(), Error> {
        let (cnonce, v) = match first {
            Some(f) => f,
            None => {
                let cnonce = nonce(8);
                let (_, v) = self
                    .login_step(json!({ "cnonce": cnonce, "encrypt_type": "3", "username": self.user }))
                    .await?;
                (cnonce, v)
            }
        };
        let data = &v["result"]["data"];
        let (Some(nonce), Some(confirm)) = (data["nonce"].as_str(), data["device_confirm"].as_str()) else {
            return match code(&v) {
                codes::NEEDS_TPAP => Err(Error::Bad("the camera wants the newer login".into())),
                c => Err(Error::Declined(c)),
            };
        };
        // The camera proves it knows the password; a wrong one stops here.
        let Some(hash) = secure::which_hash(&cnonce, nonce, confirm, &self.password) else {
            return Err(Error::Refused);
        };
        let hashed = hash.of(&self.password);
        let (_, v) = self
            .login_step(json!({
                "cnonce": cnonce,
                "encrypt_type": "3",
                "digest_passwd": secure::digest_passwd(&hashed, &cnonce, nonce),
                "username": self.user,
            }))
            .await?;
        let result = &v["result"];
        let (Some(stok), Some(seq)) = (result["stok"].as_str(), result["start_seq"].as_i64()) else {
            return match code(&v) {
                codes::SECURE_LOGIN | codes::BAD_LOGIN | -40401 => Err(Error::Refused),
                c => Err(Error::Declined(c)),
            };
        };
        let group = result["user_group"].as_str().unwrap_or("");
        if self.user != "admin" {
            info!(camera = %self.host, group, "logged in with a camera account");
        } else if !group.is_empty() && group != "root" {
            // A third-party account: control isn't allowed (pytapo).
            return Err(Error::Forbidden);
        }
        let cipher = Cbc::new(
            secure::token("lsk", &cnonce, nonce, &hashed),
            secure::token("ivb", &cnonce, nonce, &hashed),
        );
        state.session = Some(Session::Secure {
            stok: stok.to_string(),
            cipher,
            seq,
            cnonce,
            hashed,
        });
        state.known.login = Some(Login::Secure);
        debug!(camera = %self.host, hash = hash.as_str(), "logged in (secure)");
        Ok(())
    }

    /// One login-phase request for the TPAP login (no guard: `login` did).
    pub(crate) async fn tpap_step(&self, params: Value) -> Result<Value, Error> {
        Ok(self.login_step(params).await?.1)
    }

    /// The TPAP channel's request: raw bytes both ways.
    pub(crate) async fn tpap_post(&self, stok: &str, body: Vec<u8>) -> Result<Vec<u8>, Error> {
        let resp = self
            .http
            .post(format!("{}/stok={stok}/ds", self.base()))
            .header("Referer", self.base())
            .header("User-Agent", "Tapo CameraClient Android")
            .header("requestByApp", "true")
            .header("Content-Type", "application/octet-stream")
            .header("Accept", "application/octet-stream")
            .body(body)
            .send()
            .await
            .map_err(|e| self.sent_error(e))?;
        Ok(resp.bytes().await.map_err(|e| Error::Offline(e.to_string()))?.to_vec())
    }

    /// One request on the session (no re-login).
    async fn send(&self, session: &mut Session, body: &Value) -> Result<Value, Error> {
        match session {
            Session::Plain { stok } => {
                let (_, v) = self.post_json(&format!("/stok={stok}/ds"), body).await?;
                Ok(v)
            }
            Session::Secure {
                stok,
                cipher,
                seq,
                cnonce,
                hashed,
            } => {
                let sealed = B64.encode(cipher.encrypt(body.to_string().as_bytes()));
                let outer = json!({ "method": "securePassthrough", "params": { "request": sealed } }).to_string();
                let tag = secure::tag(hashed, cnonce, &outer, *seq);
                let headers = [("Seq", seq.to_string()), ("Tapo_tag", tag)];
                *seq += 1;
                let (status, bytes) = self.post(&format!("/stok={stok}/ds"), outer, &headers).await?;
                let v: Value = serde_json::from_slice(&bytes).map_err(|_| Error::Bad(format!("{status} without JSON")))?;
                match v["result"]["response"].as_str() {
                    Some(inner) => {
                        let raw = B64.decode(inner).map_err(|e| Error::Bad(e.to_string()))?;
                        let plain = cipher.decrypt(&raw).ok_or(Error::Declined(codes::INVALID_STOK))?;
                        serde_json::from_slice(&plain).map_err(|e| Error::Bad(e.to_string()))
                    }
                    // Refused before decryption: a plain error.
                    None => Ok(v),
                }
            }
            Session::Tpap(s) => tpap::send(self, s, body).await,
        }
    }

    /// `body` with a login: logs in first when needed, and once more when
    /// the session ended.
    pub async fn request(&self, body: Value) -> Result<Value, Error> {
        let mut state = self.state.lock().await;
        for again in [false, true] {
            if state.session.is_none() {
                self.login(&mut state).await?;
            }
            let Some(session) = state.session.as_mut() else {
                return Err(Error::Refused);
            };
            match self.send(session, &body).await {
                Ok(v) if [codes::INVALID_STOK, -40421].contains(&code(&v)) && !again => {
                    debug!(camera = %self.host, "the session ended; logging in again");
                    state.session = None;
                }
                Err(Error::Declined(codes::INVALID_STOK)) if !again => state.session = None,
                Err(e @ Error::Offline(_)) => {
                    state.session = None;
                    return Err(e);
                }
                Ok(v) => return Ok(v),
                Err(e) => return Err(e),
            }
        }
        Err(Error::Declined(codes::INVALID_STOK))
    }

    /// Requests in one `multipleRequest`; `child`: a hub's camera. Each
    /// answer's `result`, or its error.
    pub async fn multi(&self, child: Option<&str>, requests: &[(&str, Value)]) -> Result<Vec<Result<Value, Error>>, Error> {
        let inner = json!({
            "method": "multipleRequest",
            "params": { "requests": requests.iter().map(|(m, p)| if p.is_null() { json!({ "method": m }) } else { json!({ "method": m, "params": p }) }).collect::<Vec<_>>() },
        });
        let body = match child {
            Some(id) => json!({
                "method": "multipleRequest",
                "params": { "requests": [{ "method": "controlChild", "params": { "childControl": { "device_id": id, "request_data": inner } } }] },
            }),
            None => inner,
        };
        let v = self.request(body).await?;
        if code(&v) != 0 {
            return Err(Error::Declined(code(&v)));
        }
        let mut responses = v["result"]["responses"].clone();
        if child.is_some() {
            let outer = &responses[0];
            if code(outer) != 0 {
                return Err(Error::Declined(code(outer)));
            }
            let data = &outer["result"]["response_data"];
            if code(data) != 0 {
                return Err(Error::Declined(code(data)));
            }
            responses = data["result"]["responses"].clone();
        }
        let list = responses.as_array().cloned().unwrap_or_default();
        if list.len() != requests.len() {
            return Err(Error::Bad(format!("{} answers to {} requests", list.len(), requests.len())));
        }
        Ok(list
            .into_iter()
            .map(|r| match code(&r) {
                0 => Ok(r["result"].clone()),
                c => Err(Error::Declined(c)),
            })
            .collect())
    }

    /// One request's `result`.
    pub async fn call(&self, child: Option<&str>, method: &str, params: Value) -> Result<Value, Error> {
        self.multi(child, &[(method, params)])
            .await?
            .pop()
            .unwrap_or_else(|| Err(Error::Bad("no answer".into())))
    }

    /// Drops the session (the next request logs in again).
    pub async fn forget(&self) {
        self.state.lock().await.session = None;
    }

    /// Lets go of the device's login (hub restarts, camera removed).
    pub async fn logout(&self) {
        if self.state.lock().await.session.take().is_some() {
            info!(camera = %self.host, "Tapo session closed");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_are_read_where_pytapo_finds_them() {
        assert_eq!(
            blocked_for(&json!({ "result": { "data": { "time": 10, "max_time": 10, "sec_left": 1799 } } })),
            Some(1799)
        );
        assert_eq!(blocked_for(&json!({ "data": { "code": -40404, "sec_left": 60 } })), Some(60));
        assert_eq!(blocked_for(&json!({ "error_info": { "sec_left": 0 } })), None);
        assert_eq!(Login::parse(Login::Tpap.as_str()), Some(Login::Tpap));
    }
}
