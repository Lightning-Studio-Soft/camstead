//! HTTP and WebSocket e2e tests against a running cloud.
//!
//!   make e2e            # starts DynamoDB Local + a fresh local server
//!   make e2e ENV=dev    # deployed dev (BASE_URL / RV_URL from stack outputs)
//!
//! Env: BASE_URL (default http://localhost:8787), RV_URL (rendezvous base;
//! default BASE_URL with ws://), E2E_TARGET (local|dev|prod), E2E_EMAIL_CODE
//! (the fixed code for E2E_EMAIL_DOMAIN addresses; 424242 locally),
//! E2E_EMAIL_DOMAIN (default e2e.camstead.test).
//! Every test uses unique ids and deletes the accounts it created.

use std::time::Duration;

use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair as _};
use base64::Engine as _;
use futures::{SinkExt as _, StreamExt as _};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

/// Tests in one binary run in parallel but share the local server's clock:
/// a test that moves it, or depends on a short window (the 30 s refresh
/// grace), holds this for its whole run.
static CLOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub struct Api {
    pub base: String,
    pub rv_base: String,
    http: reqwest::Client,
}

pub fn tag() -> String {
    ulid::Ulid::generate().to_string().to_lowercase()
}

pub fn b64url(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest as _;
    hex::encode(sha2::Sha256::digest(bytes))
}

impl Api {
    pub fn from_env() -> Self {
        let base = std::env::var("BASE_URL")
            .unwrap_or_else(|_| "http://localhost:8787".into())
            .trim_end_matches('/')
            .to_string();
        let rv_base = std::env::var("RV_URL")
            .ok()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| base.replacen("http", "ws", 1))
            .trim_end_matches('/')
            .to_string();
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .expect("http client");
        Self {
            base,
            rv_base,
            http,
        }
    }

    /// True when the target is the local server (fakes and /_local routes).
    pub fn is_local(&self) -> bool {
        std::env::var("E2E_TARGET")
            .map(|t| t == "local")
            .unwrap_or(true)
    }

    /// True against prod, where e2e addresses get no fixed email code
    /// (`AuthState::e2e_code_for`): tests that sign in by email skip.
    pub fn is_prod(&self) -> bool {
        std::env::var("E2E_TARGET").is_ok_and(|t| t == "prod")
    }

    pub fn e2e_code(&self) -> String {
        std::env::var("E2E_EMAIL_CODE").unwrap_or_else(|_| "424242".into())
    }

    pub async fn call(
        &self,
        method: Method,
        path: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut req = self
            .http
            .request(method, format!("{}{}", self.base, path))
            .header("x-camstead-platform", "android")
            .header("x-camstead-device-name", "e2e");
        if let Some(t) = token {
            req = req.bearer_auth(t);
        }
        if let Some(b) = body {
            req = req.json(&b);
        }
        let resp = req.send().await.unwrap_or_else(|e| panic!("{path}: {e}"));
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        (status, serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    /// A raw POST with extra headers; returns status, JSON and `Retry-After`.
    pub async fn post_raw(
        &self,
        path: &str,
        body: Vec<u8>,
        headers: &[(&str, String)],
    ) -> (StatusCode, Value, Option<String>) {
        let mut req = self
            .http
            .post(format!("{}{}", self.base, path))
            .header("content-type", "application/json")
            .body(body);
        for (k, v) in headers {
            req = req.header(*k, v);
        }
        let resp = req.send().await.unwrap_or_else(|e| panic!("{path}: {e}"));
        let status = resp.status();
        let retry = resp
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let text = resp.text().await.unwrap_or_default();
        (
            status,
            serde_json::from_str(&text).unwrap_or(Value::Null),
            retry,
        )
    }

    pub async fn get(&self, path: &str, token: &str) -> (StatusCode, Value) {
        self.call(Method::GET, path, Some(token), None).await
    }

    pub async fn post(&self, path: &str, token: Option<&str>, body: Value) -> (StatusCode, Value) {
        self.call(Method::POST, path, token, Some(body)).await
    }

    /// Exclusive use of the local server's clock for the rest of the test
    /// (`None` against a deployed env, where time passes for real).
    pub async fn exclusive_clock(&self) -> Option<tokio::sync::MutexGuard<'static, ()>> {
        if self.is_local() {
            Some(CLOCK.lock().await)
        } else {
            None
        }
    }

    /// Lets `secs` pass: moves the local server's clock, or sleeps.
    pub async fn wait(&self, secs: i64) {
        if self.is_local() {
            let (s, v) = self
                .post("/_local/clock", None, json!({ "addSeconds": secs }))
                .await;
            assert_eq!(s, StatusCode::OK, "clock: {v}");
        } else {
            tokio::time::sleep(Duration::from_secs(secs as u64)).await;
        }
    }

    /// The server's unix time (the local server's clock can be ahead).
    pub async fn server_now(&self) -> i64 {
        if self.is_local() {
            let (_, v) = self.call(Method::GET, "/_local/clock", None, None).await;
            if let Some(t) = v["now"]
                .as_str()
                .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
            {
                return t.timestamp();
            }
        }
        chrono::Utc::now().timestamp()
    }

    /// A fresh guest session.
    pub async fn guest(&self) -> Session {
        let install = format!("e2e-{}", tag());
        let (s, v) = self
            .post("/v1/auth/guest", None, json!({ "installId": install, "deviceSecret": format!("{install}-device-secret-xxxxxxxxxxxxxxxx"), "platform": "android", "appVersion": "e2e" }))
            .await;
        assert_eq!(s, StatusCode::OK, "guest: {v}");
        Session::from(v)
    }

    /// Email sign-in (or link, with `bearer`) using an e2e address.
    pub async fn email(&self, email: &str, bearer: Option<&str>) -> (StatusCode, Value) {
        let (s, v) = self
            .post("/v1/auth/email/start", None, json!({ "email": email }))
            .await;
        assert_eq!(s, StatusCode::ACCEPTED, "email start: {v}");
        self.post(
            "/v1/auth/email/verify",
            bearer,
            json!({ "email": email, "code": self.e2e_code() }),
        )
        .await
    }

    /// A hub-signed request (`push.md`'s signature over the raw body; an
    /// empty one for GET and DELETE), stamped with the server's time.
    pub async fn hub_call(
        &self,
        hub: &TestHub,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let raw = body.map(|b| b.to_string().into_bytes()).unwrap_or_default();
        let mut req = self
            .http
            .request(method, format!("{}{}", self.base, path))
            .header("content-type", "application/json");
        for (k, v) in hub.push_headers(&raw, self.server_now().await) {
            req = req.header(k, v);
        }
        let resp = req
            .body(raw)
            .send()
            .await
            .unwrap_or_else(|e| panic!("{path}: {e}"));
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        (status, serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    /// A fresh account signed in by email (an e2e address).
    pub async fn account(&self) -> Session {
        let (s, v) = self.email(&e2e_email(), None).await;
        assert_eq!(s, StatusCode::OK, "sign in: {v}");
        Session::from(v)
    }

    /// Deletes the account behind a session (cleanup).
    pub async fn delete(&self, s: &Session) {
        let (status, v) = self
            .call(Method::DELETE, "/v1/me", Some(&s.access), None)
            .await;
        assert!(
            status == StatusCode::ACCEPTED || status == StatusCode::UNAUTHORIZED,
            "delete: {status} {v}"
        );
    }

    /// Rendezvous URL for `role` (`hub` or `device`). Locally the path picks
    /// the endpoint; a hosted WebSocket API takes `?role=` after a path. A
    /// custom domain's URL (prod's `wss://rendezvous.mycamstead.com`) has
    /// none, and `GET ?role=hub` is a 400: add the `/`, as the hub and the
    /// app do.
    pub fn rv_url(&self, role: &str) -> String {
        if self.is_local() {
            return format!("{}/v1/{role}?role={role}", self.rv_base);
        }
        let after_scheme = self
            .rv_base
            .split_once("://")
            .map_or(self.rv_base.as_str(), |(_, r)| r);
        let slash = if after_scheme.contains('/') { "" } else { "/" };
        format!("{}{slash}?role={role}", self.rv_base)
    }

    pub async fn ws(&self, role: &str) -> Ws {
        let (stream, _) = tokio_tungstenite::connect_async(self.rv_url(role))
            .await
            .unwrap_or_else(|e| panic!("connect {}: {e}", self.rv_url(role)));
        Ws(stream)
    }
}

pub fn e2e_email() -> String {
    let domain = std::env::var("E2E_EMAIL_DOMAIN").unwrap_or_else(|_| "e2e.camstead.test".into());
    format!("t-{}@{}", tag(), domain.trim_start_matches('@'))
}

/// The parts of a `Session` tests use.
#[derive(Debug, Clone)]
pub struct Session {
    pub access: String,
    pub refresh: String,
    pub user_id: String,
    pub raw: Value,
}

impl From<Value> for Session {
    fn from(v: Value) -> Self {
        Self {
            access: v["accessToken"].as_str().unwrap_or_default().to_string(),
            refresh: v["refreshToken"].as_str().unwrap_or_default().to_string(),
            user_id: v["user"]["id"].as_str().unwrap_or_default().to_string(),
            raw: v,
        }
    }
}

/// A rendezvous WebSocket.
pub struct Ws(
    pub tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
);

impl Ws {
    pub async fn send(&mut self, v: Value) {
        self.0
            .send(Message::Text(v.to_string().into()))
            .await
            .expect("ws send");
    }

    /// The next JSON frame (10 s at most); `Null` once the server closed.
    pub async fn next(&mut self) -> Value {
        self.next_within(10).await
    }

    /// The next JSON frame (`secs` at most); `Null` once the server closed.
    pub async fn next_within(&mut self, secs: u64) -> Value {
        loop {
            let msg = tokio::time::timeout(Duration::from_secs(secs), self.0.next())
                .await
                .unwrap_or_else(|_| panic!("a rendezvous frame within {secs} s"));
            match msg {
                Some(Ok(Message::Text(t))) => {
                    return serde_json::from_str(t.as_str()).expect("json frame");
                }
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => return Value::Null,
                Some(Ok(_)) => {}
            }
        }
    }

    pub async fn close(mut self) {
        let _ = self.0.close(None).await;
    }
}

/// A test hub: an Ed25519 identity, as the real hub has.
pub struct TestHub {
    pub id: String,
    pair: Ed25519KeyPair,
}

impl Default for TestHub {
    fn default() -> Self {
        Self::new()
    }
}

impl TestHub {
    pub fn new() -> Self {
        let doc = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).expect("keygen");
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            pair: Ed25519KeyPair::from_pkcs8(doc.as_ref()).expect("pkcs8"),
        }
    }

    /// The same hub id with a different key (an imposter).
    pub fn imposter(&self) -> Self {
        Self {
            id: self.id.clone(),
            ..Self::new()
        }
    }

    pub fn public_key(&self) -> String {
        b64url(self.pair.public_key().as_ref())
    }

    pub fn sign(&self, message: &[u8]) -> String {
        b64url(self.pair.sign(message).as_ref())
    }

    /// Connects to `/v1/hub` and answers the challenge. Returns the socket
    /// and the server's answer to `hello`.
    pub async fn connect(&self, api: &Api) -> (Ws, Value) {
        let mut ws = api.ws("hub").await;
        let challenge = ws.next().await;
        assert_eq!(challenge["type"], "challenge", "{challenge}");
        let nonce = challenge["nonce"].as_str().expect("nonce");
        ws.send(json!({
            "type": "hello", "hubId": self.id, "publicKey": self.public_key(),
            "signature": self.sign(format!("camstead-rv-hub:{nonce}").as_bytes()), "version": "e2e"
        }))
        .await;
        let answer = ws.next().await;
        (ws, answer)
    }

    /// An envelope signed by this hub for `session_id`.
    pub fn envelope(&self, session_id: &str, seq: u64, body: &Value) -> Value {
        signed_envelope(&self.id, session_id, seq, body, |m| self.sign(m))
    }

    /// Push relay headers for `body`, stamped and signed with `now`
    /// (`camstead-push:<timestamp>:<hex sha256(body)>`, contracts/push.md).
    pub fn push_headers(&self, body: &[u8], now: i64) -> Vec<(&'static str, String)> {
        let input = format!("camstead-push:{now}:{}", sha256_hex(body));
        vec![
            ("x-camstead-hub", self.id.clone()),
            ("x-camstead-timestamp", now.to_string()),
            ("x-camstead-signature", self.sign(input.as_bytes())),
        ]
    }
}

/// `{from, seq, sentAt, body, signature}` per contracts/signaling.md.
pub fn signed_envelope(
    from: &str,
    session_id: &str,
    seq: u64,
    body: &Value,
    sign: impl Fn(&[u8]) -> String,
) -> Value {
    let body_b64 = b64url(body.to_string().as_bytes());
    let signature = sign(format!("camstead-rv:{session_id}:{seq}:{body_b64}").as_bytes());
    json!({
        "from": from, "seq": seq,
        "sentAt": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        "body": body_b64, "signature": signature,
    })
}
