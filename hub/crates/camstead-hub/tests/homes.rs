//! The hub's side of Camstead accounts (`contracts/homes.md`): linking,
//! rejoining as owner from the home network, camera claims, requests to
//! join, encrypted backups and restores, and the cloud alert history, end
//! to end through the API against a fake Camstead cloud (a small HTTP
//! server that checks the hub's signatures and records what it got).

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey};
use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Method, Request, StatusCode, Uri};
use axum::response::IntoResponse;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use camstead_core::api::*;
use camstead_core::clock::{Clock, FakeClock};
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, DriverInfo, StreamSource};
use camstead_hub::cameras::Notifier;
use camstead_hub::net::{Cidr, Interfaces};
use camstead_hub::state::AppState;
use camstead_hub::{HubOptions, api};
use chrono::{DateTime, Utc};
use futures::StreamExt;
use futures::stream::BoxStream;
use serde_json::{Value, json};
use tower::ServiceExt;

const JPEG: &[u8] = &[0xff, 0xd8, 0xff, 0xd9];
const HUB_LAN: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 76);
const HOME_PHONE: &str = "192.168.1.20";
const CAMERA_PASSWORD: &str = "pw-secret-camera";
const KID: &str = "test-key";
const ISSUER: &str = "https://api.camstead.test";
const ACCOUNT: &str = "0192d3a4-0000-7000-8000-000000000a01";

fn t(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
}

// ---------------------------------------------------------------- a fake camera

/// A camera with a serial per host; `10.0.0.66` was factory reset (it takes
/// `admin` with no password, its factory login).
struct FakeDriver(String);

#[async_trait]
impl CameraDriver for FakeDriver {
    fn host(&self) -> &str {
        &self.0
    }
    fn stream_source(&self, stream: StreamId) -> StreamSource {
        StreamSource {
            url: format!("rtsp://127.0.0.1:9/{}", stream.as_str()),
            username: "u".into(),
            password: "p".into(),
        }
    }
    async fn snapshot(&self, _stream: StreamId) -> Result<bytes::Bytes, DriverError> {
        Ok(bytes::Bytes::from_static(JPEG))
    }
    async fn ptz(&self, _req: &PtzRequest) -> Result<(), DriverError> {
        Ok(())
    }
    async fn siren(&self, _on: bool, _duration: Option<u32>) -> Result<(), DriverError> {
        Ok(())
    }
    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        Ok(futures::stream::pending().boxed())
    }
    async fn close(&self) {}
}

struct FakeFactory;

#[async_trait]
impl DriverFactory for FakeFactory {
    fn brand(&self) -> &'static str {
        "fake"
    }
    async fn connect(&self, req: &ConnectRequest) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
        let reset = req.host == "10.0.0.66";
        let factory_login = reset && req.username == "admin" && req.password.is_empty();
        if !factory_login && req.password != CAMERA_PASSWORD {
            return Err(DriverError::AuthFailed);
        }
        let info = DriverInfo {
            name: "Front Door".into(),
            model: Some("Fake 1".into()),
            firmware: None,
            // No serial: a camera that can't be claimed.
            serial: match req.host.as_str() {
                "10.0.0.99" => None,
                // What some cameras report instead of a serial.
                "10.0.0.7" => Some("000000".into()),
                "10.0.0.8" => Some("unknown".into()),
                host => Some(format!("sn-{host}")),
            },
            capabilities: Capabilities {
                snapshot: true,
                detections: vec![Detection::Person],
                ..Capabilities::default()
            },
            streams: vec![StreamInfo {
                id: StreamId::Sub,
                codec: "h264".into(),
                width: 640,
                height: 360,
                fps: 10,
                bitrate_kbps: 512,
            }],
            channel: None,
            extra: json!({}),
            factory_login,
        };
        Ok((self.restore(&req.host, "", "", &json!({}))?, info))
    }
    fn restore(&self, host: &str, _u: &str, _p: &str, _x: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        Ok(Arc::new(FakeDriver(host.into())))
    }
}

// ---------------------------------------------------------------- a fake cloud

/// What the fake cloud answers and what it got.
struct Cloud {
    /// The hub's key, to check its signatures (set once the hub runs).
    hub_key: Mutex<Option<String>>,
    /// The token keys it hands out at linking.
    jwks: Value,
    link_status: Mutex<u16>,
    refresh_status: Mutex<u16>,
    /// Camera hash → claim answer (default `claimed`).
    claims: Mutex<HashMap<String, Value>>,
    joins: Mutex<HashMap<String, Value>>,
    backup_status: Mutex<u16>,
    history_status: Mutex<u16>,
    /// Every call: (method, path, body).
    calls: Mutex<Vec<(String, String, Value)>>,
    bad_signatures: Mutex<u32>,
    /// `GET /v1/homes/plan`'s answer (`None`: 404, as a cloud without it).
    plan: Mutex<Option<Value>>,
    /// Frames for the hub's rendezvous socket (`"kick"` closes it).
    rv: tokio::sync::broadcast::Sender<String>,
    /// `hello`s the rendezvous took (one per connection).
    hellos: std::sync::atomic::AtomicUsize,
}

impl Cloud {
    fn new(jwks: Value) -> Arc<Self> {
        Arc::new(Self {
            hub_key: Mutex::new(None),
            jwks,
            link_status: Mutex::new(200),
            refresh_status: Mutex::new(200),
            claims: Mutex::default(),
            joins: Mutex::default(),
            backup_status: Mutex::new(200),
            history_status: Mutex::new(204),
            calls: Mutex::default(),
            bad_signatures: Mutex::new(0),
            plan: Mutex::new(None),
            rv: tokio::sync::broadcast::channel(16).0,
            hellos: std::sync::atomic::AtomicUsize::new(0),
        })
    }

    /// A frame to the hub on its rendezvous socket.
    fn say(&self, frame: &str) {
        let _ = self.rv.send(frame.to_string());
    }

    fn hellos(&self) -> usize {
        self.hellos.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn calls(&self, method: &str, prefix: &str) -> Vec<(String, Value)> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|(m, p, _)| m == method && p.starts_with(prefix))
            .map(|(_, p, b)| (p.clone(), b.clone()))
            .collect()
    }

    fn signed(&self, headers: &HeaderMap, body: &[u8]) -> bool {
        let Some(key) = self.hub_key.lock().unwrap().clone() else {
            return false;
        };
        let h = |n: &str| headers.get(n).and_then(|v| v.to_str().ok()).unwrap_or_default().to_string();
        let (ts, sig) = (h("x-camstead-timestamp"), h("x-camstead-signature"));
        let input = camstead_hub::push::signing_input(&ts, body);
        let ok = UnparsedPublicKey::new(&ED25519, URL_SAFE_NO_PAD.decode(key).unwrap())
            .verify(input.as_bytes(), &URL_SAFE_NO_PAD.decode(sig).unwrap_or_default())
            .is_ok();
        if !ok {
            *self.bad_signatures.lock().unwrap() += 1;
        }
        ok
    }
}

async fn fake_cloud(
    axum::extract::State(c): axum::extract::State<Arc<Cloud>>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> axum::response::Response {
    let path = uri.path().to_string();
    let json_body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    c.calls.lock().unwrap().push((method.to_string(), path.clone(), json_body.clone()));
    let reply = |status: u16, v: Value| (StatusCode::from_u16(status).unwrap(), axum::Json(v)).into_response();
    if path == "/v1/relay/push" {
        let n = json_body["messages"].as_array().map_or(0, Vec::len);
        return reply(200, json!({ "results": vec![json!({ "status": "sent" }); n] }));
    }
    if !path.starts_with("/v1/homes/") {
        return reply(404, json!({ "error": { "code": "not_found", "message": "" } }));
    }
    if !c.signed(&headers, &body) {
        return reply(401, json!({ "error": { "code": "bad_signature", "message": "" } }));
    }
    // A link ticket here is `link:<account>`, any other is ACCOUNT's.
    let link = || {
        let last = c.calls("POST", "/v1/homes/link").pop();
        let ticket = last.map(|(_, b)| b["ticket"].as_str().unwrap_or_default().to_string());
        let account = ticket.as_deref().and_then(|t| t.strip_prefix("link:")).unwrap_or(ACCOUNT);
        json!({ "accountId": account, "email": "o***@example.com", "issuer": ISSUER,
                "keys": c.jwks.clone(), "linkedAt": "2026-10-12T16:00:00.000Z" })
    };
    match (method.as_str(), path.as_str()) {
        ("POST", "/v1/homes/link") => match *c.link_status.lock().unwrap() {
            200 => reply(200, link()),
            s => reply(s, json!({ "error": { "code": "invalid_token", "message": "" } })),
        },
        ("PUT", "/v1/homes/link") => match *c.refresh_status.lock().unwrap() {
            200 => reply(200, link()),
            s => reply(s, json!({ "error": { "code": "not_linked", "message": "" } })),
        },
        ("DELETE", "/v1/homes/link") => reply(204, Value::Null),
        // A member ticket here is `member:<account>`.
        ("POST", "/v1/homes/members") => match json_body["ticket"].as_str().and_then(|t| t.strip_prefix("member:")) {
            Some(account) => reply(200, json!({ "accountId": account })),
            None => reply(400, json!({ "error": { "code": "invalid_token", "message": "" } })),
        },
        ("GET", "/v1/homes/plan") => match c.plan.lock().unwrap().clone() {
            Some(plan) => reply(200, plan),
            None => reply(404, json!({ "error": { "code": "not_found", "message": "" } })),
        },
        ("POST", "/v1/homes/claims") => {
            let hash = json_body["camera"].as_str().unwrap_or_default();
            let answer = c.claims.lock().unwrap().get(hash).cloned();
            reply(200, answer.unwrap_or_else(|| json!({ "state": "claimed" })))
        }
        ("PUT", "/v1/homes/backup") => match *c.backup_status.lock().unwrap() {
            200 => reply(200, json!({ "hubId": "x" })),
            s => reply(s, json!({ "error": { "code": "plan_required", "message": "" } })),
        },
        ("POST", "/v1/homes/history") => match *c.history_status.lock().unwrap() {
            204 => StatusCode::NO_CONTENT.into_response(),
            200 => reply(200, json!({ "days": 1 })),
            s => reply(s, json!({ "error": { "code": "plan_required", "message": "" } })),
        },
        ("DELETE", p) if p.starts_with("/v1/homes/claims/") => StatusCode::NO_CONTENT.into_response(),
        ("GET", p) if p.starts_with("/v1/homes/join-requests/") => {
            let id = p.trim_start_matches("/v1/homes/join-requests/");
            match c.joins.lock().unwrap().get(id).cloned() {
                Some(v) => reply(200, v),
                None => reply(404, json!({ "error": { "code": "not_found", "message": "" } })),
            }
        }
        ("POST", p) if p.starts_with("/v1/homes/join-requests/") && p.ends_with("/invite") => StatusCode::NO_CONTENT.into_response(),
        _ => reply(404, json!({ "error": { "code": "not_found", "message": "" } })),
    }
}

/// The rendezvous at `/v1/hub` (contracts/signaling.md): a challenge, `ready`
/// for any `hello`, then whatever the test says.
async fn rendezvous(
    axum::extract::State(c): axum::extract::State<Arc<Cloud>>,
    ws: axum::extract::ws::WebSocketUpgrade,
) -> axum::response::Response {
    use axum::extract::ws::Message;
    ws.on_upgrade(move |mut socket| async move {
        let mut said = c.rv.subscribe();
        let challenge = json!({ "type": "challenge", "nonce": "n1" }).to_string();
        if socket.send(Message::Text(challenge.into())).await.is_err() {
            return;
        }
        loop {
            tokio::select! {
                msg = socket.recv() => {
                    let Some(Ok(msg)) = msg else { return };
                    let Message::Text(t) = msg else { continue };
                    let v: Value = serde_json::from_str(&t).unwrap_or_default();
                    if v["type"] == "hello" {
                        c.hellos.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        let ready = json!({ "type": "ready" }).to_string();
                        let _ = socket.send(Message::Text(ready.into())).await;
                    }
                }
                frame = said.recv() => match frame {
                    Ok(f) if f == "kick" => {
                        let _ = socket.send(Message::Close(None)).await;
                        return;
                    }
                    Ok(f) => {
                        let _ = socket.send(Message::Text(f.into())).await;
                    }
                    Err(_) => return,
                },
            }
        }
    })
}

async fn serve_cloud(cloud: Arc<Cloud>) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let app = Router::new()
        .route("/v1/hub", axum::routing::get(rendezvous))
        .fallback(fake_cloud)
        .with_state(cloud);
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    url
}

// ---------------------------------------------------------------- the cloud's token keys

struct Keys {
    pair: Ed25519KeyPair,
}

impl Keys {
    fn new() -> Self {
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        Self {
            pair: Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap(),
        }
    }

    fn jwks(&self, kid: &str) -> Value {
        json!({ "keys": [ { "kty": "OKP", "crv": "Ed25519", "alg": "EdDSA", "use": "sig", "kid": kid,
                            "x": URL_SAFE_NO_PAD.encode(self.pair.public_key().as_ref()) } ] })
    }

    /// A rejoin token as the cloud signs it.
    fn token(&self, kid: &str, claims: &Value) -> String {
        let header = URL_SAFE_NO_PAD.encode(json!({ "typ": "rejoin+jwt", "alg": "EdDSA", "kid": kid }).to_string());
        let payload = URL_SAFE_NO_PAD.encode(claims.to_string());
        let signing = format!("{header}.{payload}");
        format!("{signing}.{}", URL_SAFE_NO_PAD.encode(self.pair.sign(signing.as_bytes()).as_ref()))
    }
}

fn device_key() -> String {
    let pkcs8 = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
    URL_SAFE_NO_PAD.encode(Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap().public_key().as_ref())
}

fn claims(hub: &str, now: DateTime<Utc>, dpk: &str, jti: &str) -> Value {
    json!({ "iss": ISSUER, "aud": format!("camstead-hub:{hub}"), "sub": ACCOUNT,
            "iat": now.timestamp(), "exp": now.timestamp() + 300, "jti": jti, "dpk": dpk })
}

// ---------------------------------------------------------------- the hub

struct Hub {
    state: AppState,
    app: Router,
    clock: Arc<FakeClock>,
    cloud: Arc<Cloud>,
    keys: Keys,
    dir: PathBuf,
}

impl Drop for Hub {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

struct Setup {
    /// The hub reaches Camstead cloud for away access (claims checked
    /// without a link).
    camstead: bool,
    /// Where its Camstead cloud is: the fake, or nothing listening.
    cloud_down: bool,
    can_restart: bool,
    dir: Option<PathBuf>,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            camstead: true,
            cloud_down: false,
            can_restart: true,
            dir: None,
        }
    }
}

async fn hub_with(setup: Setup) -> Hub {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let keys = Keys::new();
    let cloud = Cloud::new(keys.jwks(KID));
    let url = if setup.cloud_down {
        "http://127.0.0.1:9".to_string()
    } else {
        serve_cloud(Arc::clone(&cloud)).await
    };
    let dir = setup
        .dir
        .unwrap_or_else(|| std::env::temp_dir().join(format!("camstead-homes-test-{}", camstead_core::ids::new_id())));
    let clock = Arc::new(FakeClock::new(t("2026-10-12T16:00:00Z")));
    let notifier: Notifier = Arc::new(|_c: &Camera, _e: &Event| {});
    let opts = HubOptions {
        data_dir: dir.clone(),
        interfaces: Interfaces {
            lan: vec![IpAddr::V4(HUB_LAN)],
            vpn: vec![IpAddr::V4(Ipv4Addr::new(100, 101, 102, 103))],
            ..Default::default()
        },
        watch_network: false,
        watch_disk: false,
        advertise: Vec::new(),
        api_port: 8443,
        udp_port: 0,
        clock: clock.clone() as Arc<dyn Clock>,
        factories: vec![Arc::new(FakeFactory)],
        notifier,
        cloud_url: setup.camstead.then(|| url.clone()),
        no_cloud: false,
        this_phone: false,
        hosted_cloud_url: url,
        stun_servers: Vec::new(),
        turn: None,
        relay_status_ttl: camstead_hub::relay::DEFAULT_STATUS_TTL,
        home_networks: Vec::new(),
        can_restart: setup.can_restart,
        random: Arc::new(camstead_core::random::FakeRandom::new(7)),
        secrets_key: None,
    };
    let state = camstead_hub::start(opts).await.unwrap();
    *cloud.hub_key.lock().unwrap() = Some(state.identity.public_key.clone());
    let app = api::router(state.clone());
    Hub {
        state,
        app,
        clock,
        cloud,
        keys,
        dir,
    }
}

async fn hub() -> Hub {
    hub_with(Setup::default()).await
}

/// A request from `from` (`None`: no peer address known).
struct Call<'a> {
    method: Method,
    path: &'a str,
    token: Option<&'a str>,
    body: Option<Value>,
    from: Option<&'a str>,
    tunnel: bool,
}

impl Hub {
    async fn send(&self, c: Call<'_>) -> (StatusCode, Value) {
        let mut req = Request::builder().method(c.method).uri(c.path);
        if let Some(t) = c.token {
            req = req.header("authorization", format!("Bearer {t}"));
        }
        if let Some(ip) = c.from {
            req = req.extension(ConnectInfo(SocketAddr::new(ip.parse().unwrap(), 50_000)));
        }
        if c.tunnel {
            req = req
                .extension(camstead_hub::remote::TunnelSession("s1".into()))
                .extension(camstead_hub::remote::TunnelDevice("d1".into()));
        }
        let req = match c.body {
            Some(b) => req
                .header("content-type", "application/json")
                .body(Body::from(b.to_string()))
                .unwrap(),
            None => req.body(Body::empty()).unwrap(),
        };
        let resp = self.app.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let bytes = axum::body::to_bytes(resp.into_body(), 1 << 22).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    async fn call(&self, method: Method, path: &str, token: Option<&str>, body: Option<Value>) -> (StatusCode, Value) {
        self.send(Call {
            method,
            path,
            token,
            body,
            from: Some(HOME_PHONE),
            tunnel: false,
        })
        .await
    }

    async fn pair(&self, name: &str) -> String {
        let uri = api::next_pairing_code(&self.state).unwrap().uri;
        let code = uri.split("&c=").nth(1).unwrap().split('&').next().unwrap().to_string();
        let (status, body) = self
            .call(
                Method::POST,
                "/v1/pair",
                None,
                Some(json!({ "code": code, "deviceName": name, "platform": "android", "publicKey": device_key() })),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body["token"].as_str().unwrap().to_string()
    }

    async fn link(&self, owner: &str) {
        let (status, body) = self
            .call(Method::PUT, "/v1/hub/account", Some(owner), Some(json!({ "ticket": "ticket-1" })))
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["linked"], true);
    }

    async fn add(&self, owner: &str, host: &str, password: &str, take_over: bool) -> (StatusCode, Value) {
        let mut req = json!({ "brand": "fake", "host": host, "username": "admin", "password": password });
        if take_over {
            req["takeOver"] = json!(true);
        }
        self.call(Method::POST, "/v1/cameras", Some(owner), Some(req)).await
    }

    async fn audit(&self, owner: &str) -> Vec<Value> {
        let (status, body) = self.call(Method::GET, "/v1/audit", Some(owner), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body["entries"].as_array().unwrap().clone()
    }

    fn token(&self, claims: &Value) -> String {
        self.keys.token(KID, claims)
    }
}

async fn eventually<F: Fn() -> bool>(what: &str, f: F) {
    for _ in 0..200 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("timed out waiting for {what}");
}

fn has(entries: &[Value], action: &str) -> bool {
    entries.iter().any(|e| e["action"] == action)
}

// ---------------------------------------------------------------- linking

#[tokio::test]
async fn linking_unlinking_and_the_accounts_own_unlink() {
    let h = hub().await;
    let owner = h.pair("Owner phone").await;
    let member = h.pair("Kid tablet").await;
    // A camera from before the link is claimed once linked.
    assert_eq!(h.add(&owner, "192.168.1.50", CAMERA_PASSWORD, false).await.0, StatusCode::CREATED);

    let (status, body) = h.call(Method::GET, "/v1/hub/account", Some(&owner), None).await;
    assert_eq!(
        (status, &body),
        (
            StatusCode::OK,
            &json!({ "linked": false, "email": null, "linkedAt": null, "available": true })
        )
    );
    assert_eq!(
        h.call(Method::GET, "/v1/hub/account", Some(&member), None).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        h.call(Method::PUT, "/v1/hub/account", Some(&member), Some(json!({ "ticket": "t" })))
            .await
            .0,
        StatusCode::FORBIDDEN
    );

    // A refused ticket.
    *h.cloud.link_status.lock().unwrap() = 400;
    let (status, body) = h
        .call(Method::PUT, "/v1/hub/account", Some(&owner), Some(json!({ "ticket": "bad" })))
        .await;
    assert_eq!(
        (status, body["error"]["code"].as_str()),
        (StatusCode::BAD_REQUEST, Some("invalid_ticket"))
    );
    *h.cloud.link_status.lock().unwrap() = 200;

    let claimed_before = h.cloud.calls("POST", "/v1/homes/claims").len();
    h.link(&owner).await;
    let link = h.cloud.calls("POST", "/v1/homes/link");
    let sent = &link.last().unwrap().1;
    assert_eq!(sent["ticket"], "ticket-1");
    assert_eq!(sent["publicKey"], h.state.identity.public_key);
    assert_eq!(sent["certFingerprint"], h.state.identity.cert_fingerprint);
    assert_eq!(sent["lanAddresses"], json!(["192.168.1.76:8443"]));
    let (_, body) = h.call(Method::GET, "/v1/hub/account", Some(&owner), None).await;
    assert_eq!(
        (body["linked"].as_bool(), body["email"].as_str()),
        (Some(true), Some("o***@example.com"))
    );
    assert_eq!(body["linkedAt"], "2026-10-12T16:00:00.000Z");
    eventually("the existing camera claimed", || {
        h.cloud.calls("POST", "/v1/homes/claims").len() > claimed_before
    })
    .await;
    assert!(has(&h.audit(&owner).await, "accountLinked"));

    // Unlinked on the hub: the keys go at once, the cloud is told.
    assert_eq!(
        h.call(Method::DELETE, "/v1/hub/account", Some(&owner), None).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(h.call(Method::GET, "/v1/hub/account", Some(&owner), None).await.1["linked"], false);
    eventually("the cloud told", || !h.cloud.calls("DELETE", "/v1/homes/link").is_empty()).await;
    assert!(has(&h.audit(&owner).await, "accountUnlinked"));

    // Unlinked from the account side: the daily refresh finds out.
    h.link(&owner).await;
    camstead_hub::account::refresh(&h.state).await;
    assert!(h.state.homes.link().is_some(), "a refresh keeps the link");
    *h.cloud.refresh_status.lock().unwrap() = 404;
    camstead_hub::account::refresh(&h.state).await;
    assert!(h.state.homes.link().is_none());
    let entries = h.audit(&owner).await;
    assert!(
        entries
            .iter()
            .any(|e| e["action"] == "accountUnlinked" && e["actor"] == "Camstead account")
    );
    assert_eq!(*h.cloud.bad_signatures.lock().unwrap(), 0, "every call was signed by the hub");
}

#[tokio::test]
async fn linking_needs_the_cloud() {
    let h = hub_with(Setup {
        cloud_down: true,
        ..Setup::default()
    })
    .await;
    let owner = h.pair("Owner phone").await;
    let (status, body) = h
        .call(Method::PUT, "/v1/hub/account", Some(&owner), Some(json!({ "ticket": "t" })))
        .await;
    assert_eq!(
        (status, body["error"]["code"].as_str()),
        (StatusCode::BAD_GATEWAY, Some("cloud_unreachable"))
    );
}

// ---------------------------------------------------------------- rejoin

#[tokio::test]
async fn rejoin_only_from_home_with_a_good_token_once() {
    let h = hub().await;
    let owner = h.pair("Old phone").await;
    let admin = h.pair("Admin phone").await;
    // Make the second phone an admin with push, to hear about the rejoin.
    let devices = h.call(Method::GET, "/v1/devices", Some(&owner), None).await.1;
    let admin_id = devices["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["name"] == "Admin phone")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (status, _) = h
        .call(
            Method::PATCH,
            &format!("/v1/devices/{admin_id}"),
            Some(&owner),
            Some(json!({ "role": "admin" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let seed = [7u8; 32];
    let x25519 = camstead_alerts::push::public_key(&seed).unwrap();
    let (status, _) = h
        .call(
            Method::PUT,
            "/v1/devices/current/push",
            Some(&admin),
            Some(json!({ "provider": "fcm", "token": "tok-admin", "publicKey": x25519 })),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let hub_id = h.state.identity.hub_id.clone();
    let dpk = device_key();
    let now = h.clock.now();
    let body = |token: String| json!({ "token": token, "deviceName": "New phone", "platform": "ios", "publicKey": dpk });
    let rejoin = |token: String, from: Option<&'static str>, tunnel: bool| {
        let body = body(token);
        let h = &h;
        async move {
            h.send(Call {
                method: Method::POST,
                path: "/v1/rejoin",
                token: None,
                body: Some(body),
                from,
                tunnel,
            })
            .await
        }
    };
    let good = || h.token(&claims(&hub_id, now, &dpk, "jti-good"));

    // Not linked yet.
    let (status, err) = rejoin(good(), Some(HOME_PHONE), false).await;
    assert_eq!((status, err["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("not_linked")));
    h.link(&owner).await;

    // Only from the home network: not from elsewhere, a VPN, through a
    // remote session, or when the peer is unknown.
    for (from, tunnel) in [
        (Some("8.8.8.8"), false),
        (Some("100.101.102.20"), false),
        (Some("192.168.2.20"), false),
        (Some("127.0.0.1"), false),
        (Some(HOME_PHONE), true),
        (None, false),
    ] {
        let (status, err) = rejoin(good(), from, tunnel).await;
        assert_eq!(
            (status, err["error"]["code"].as_str()),
            (StatusCode::FORBIDDEN, Some("not_home")),
            "{from:?} tunnel {tunnel}"
        );
    }

    // Bad tokens, from home.
    let other_keys = Keys::new();
    let refused = [
        (
            "expired",
            h.token(&claims(&hub_id, now - chrono::Duration::seconds(361), &dpk, "j1")),
        ),
        (
            "another hub's",
            h.token(&claims("0192a8f0-0000-7000-8000-000000000002", now, &dpk, "j2")),
        ),
        ("another key", other_keys.token(KID, &claims(&hub_id, now, &dpk, "j3"))),
        ("an unpinned key", other_keys.token("other-kid", &claims(&hub_id, now, &dpk, "j4"))),
        ("another phone's", h.token(&claims(&hub_id, now, &device_key(), "j5"))),
        ("another account's", {
            let mut c = claims(&hub_id, now, &dpk, "j6");
            c["sub"] = json!("someone-else");
            h.token(&c)
        }),
    ];
    for (why, token) in refused {
        let (status, err) = rejoin(token, Some(HOME_PHONE), false).await;
        assert_eq!(
            (status, err["error"]["code"].as_str()),
            (StatusCode::UNAUTHORIZED, Some("rejoin_refused")),
            "{why}"
        );
    }

    // A good one: owner, the old owner an admin, the activity log, a notice.
    let (status, paired) = rejoin(good(), Some(HOME_PHONE), false).await;
    assert_eq!(status, StatusCode::OK, "{paired}");
    assert_eq!(paired["role"], "owner");
    assert_eq!(paired["hub"]["id"], hub_id.as_str());
    let new = paired["token"].as_str().unwrap().to_string();
    let me = h.call(Method::GET, "/v1/devices/current", Some(&new), None).await.1;
    assert_eq!(
        (me["role"].as_str(), me["name"].as_str(), me["platform"].as_str()),
        (Some("owner"), Some("New phone"), Some("ios"))
    );
    assert_eq!(
        h.call(Method::GET, "/v1/devices/current", Some(&owner), None).await.1["role"],
        "admin"
    );
    let entries = h.audit(&new).await;
    let rejoined = entries.iter().find(|e| e["action"] == "rejoined").unwrap();
    assert_eq!(
        (rejoined["actor"].as_str(), rejoined["detail"].as_str()),
        (Some("New phone"), Some("owner"))
    );
    assert!(
        entries
            .iter()
            .any(|e| e["action"] == "roleChanged" && e["subject"] == "Old phone" && e["detail"] == "admin")
    );
    eventually("a notice to the admin", || !h.cloud.calls("POST", "/v1/relay/push").is_empty()).await;
    let push = h.cloud.calls("POST", "/v1/relay/push").remove(0).1;
    let msg = &push["messages"][0];
    assert_eq!(
        (msg["token"].as_str(), msg["collapseKey"].as_str()),
        (Some("tok-admin"), Some(format!("notice-{hub_id}").as_str()))
    );
    let plain = camstead_alerts::push::decrypt(&seed, &hub_id, msg["ciphertext"].as_str().unwrap()).unwrap();
    let plain: Value = serde_json::from_slice(&plain).unwrap();
    assert_eq!(
        (plain["kind"].as_str(), plain["notice"].as_str()),
        (Some("notice"), Some("rejoined"))
    );
    assert_eq!(plain["deviceName"], "New phone");
    assert_eq!(push["messages"].as_array().unwrap().len(), 1, "only the admin has push");

    // The same token again: refused (a replay).
    h.clock.advance(chrono::Duration::seconds(61));
    let (status, err) = rejoin(good(), Some(HOME_PHONE), false).await;
    assert_eq!(
        (status, err["error"]["message"].as_str()),
        (StatusCode::UNAUTHORIZED, Some("rejoin refused: token already used"))
    );

    // Ten tries a minute.
    for i in 0..9 {
        let _ = rejoin(format!("junk-{i}"), Some(HOME_PHONE), false).await;
    }
    let (status, _) = rejoin(good(), Some(HOME_PHONE), false).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
}

/// An eero or a Deco hands out a /22: a phone on another of its /24s is at
/// home too, and one past it isn't.
#[tokio::test]
async fn a_phone_rejoins_from_anywhere_on_the_hubs_own_network() {
    let h = hub().await;
    let owner = h.pair("Old phone").await;
    h.link(&owner).await;
    h.state.reach.set_interfaces(Interfaces {
        lan_ranges: vec![Cidr::parse("192.168.0.0/22").unwrap()],
        ..h.state.reach.interfaces()
    });
    let rejoin = |jti: &str, from: &'static str| {
        let dpk = device_key();
        let token = h.token(&claims(&h.state.identity.hub_id, h.clock.now(), &dpk, jti));
        h.send(Call {
            method: Method::POST,
            path: "/v1/rejoin",
            token: None,
            body: Some(json!({ "token": token, "deviceName": "New phone", "platform": "ios", "publicKey": dpk })),
            from: Some(from),
            tunnel: false,
        })
    };
    for (jti, from) in [("r1", "192.168.4.20"), ("r2", "10.0.0.20"), ("r3", "100.101.102.20")] {
        let (status, err) = rejoin(jti, from).await;
        assert_eq!(
            (status, err["error"]["code"].as_str()),
            (StatusCode::FORBIDDEN, Some("not_home")),
            "{from}"
        );
    }
    let (status, paired) = rejoin("r4", "192.168.3.20").await;
    assert_eq!((status, paired["role"].as_str()), (StatusCode::OK, Some("owner")), "{paired}");
}

const ANA: &str = "0192d3a4-0000-7000-8000-000000000b02";
const KIM: &str = "0192d3a4-0000-7000-8000-000000000c03";

impl Hub {
    async fn device_id(&self, token: &str) -> String {
        let me = self.call(Method::GET, "/v1/devices/current", Some(token), None).await.1;
        me["id"].as_str().unwrap().to_string()
    }

    async fn give_account(&self, token: &str, ticket: &str) -> (StatusCode, Value) {
        let body = json!({ "ticket": ticket });
        self.call(Method::PUT, "/v1/me/account", Some(token), Some(body)).await
    }

    /// `account`'s new phone, at home, with a good token.
    async fn comes_back(&self, account: &str, name: &str, jti: &str) -> (StatusCode, Value) {
        let dpk = device_key();
        let mut c = claims(&self.state.identity.hub_id, self.clock.now(), &dpk, jti);
        c["sub"] = json!(account);
        self.send(Call {
            method: Method::POST,
            path: "/v1/rejoin",
            token: None,
            body: Some(json!({ "token": self.token(&c), "deviceName": name, "platform": "ios", "publicKey": dpk })),
            from: Some(HOME_PHONE),
            tunnel: false,
        })
        .await
    }
}

/// Everyone in a home comes back by signing in (ADR 0126): with what their
/// phone has, never as owner, until their last phone is removed.
#[tokio::test]
async fn a_member_comes_back_with_what_their_phone_had() {
    let h = hub().await;
    let owner = h.pair("Owner phone").await;
    let ana = h.pair("Ana's phone").await;

    // Nobody's account without an owner account, and a phone says only whose
    // it is itself.
    let none = h.call(Method::GET, "/v1/me/account", Some(&ana), None).await.1;
    assert_eq!(none, json!({ "linked": false }));
    let (status, err) = h.give_account(&ana, &format!("member:{ANA}")).await;
    assert_eq!((status, err["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("not_linked")));
    assert_eq!(h.call(Method::GET, "/v1/me/account", None, None).await.0, StatusCode::UNAUTHORIZED);
    h.link(&owner).await;
    assert_eq!(h.comes_back(ANA, "Early", "e1").await.0, StatusCode::UNAUTHORIZED);
    let (status, err) = h.give_account(&ana, "junk").await;
    assert_eq!(
        (status, err["error"]["code"].as_str()),
        (StatusCode::BAD_REQUEST, Some("invalid_ticket"))
    );
    let (status, mine) = h.give_account(&ana, &format!("member:{ANA}")).await;
    assert_eq!((status, mine), (StatusCode::OK, json!({ "linked": true, "accountId": ANA })));

    // A viewer without history now, whatever the phone paired as.
    let ana_id = h.device_id(&ana).await;
    let access = json!({ "role": "viewer", "permissions": { "live": true, "history": false } });
    let path = format!("/v1/devices/{ana_id}");
    let (status, _) = h.call(Method::PATCH, &path, Some(&owner), Some(access)).await;
    assert_eq!(status, StatusCode::OK);

    let (status, back) = h.comes_back(ANA, "Ana's new phone", "a1").await;
    assert_eq!(status, StatusCode::OK, "{back}");
    assert_eq!(back["role"], "viewer");
    let new = back["token"].as_str().unwrap().to_string();
    let old_me = h.call(Method::GET, "/v1/devices/current", Some(&ana), None).await.1;
    let new_me = h.call(Method::GET, "/v1/devices/current", Some(&new), None).await.1;
    for k in ["role", "scope", "guest", "permissions", "cameraPermissions"] {
        assert_eq!(new_me[k], old_me[k], "{k}");
    }
    assert_eq!(new_me["permissions"]["history"], false);
    let still = h.call(Method::GET, "/v1/devices/current", Some(&owner), None).await.1;
    assert_eq!(still["role"], "owner", "nobody was demoted");
    let entries = h.audit(&owner).await;
    let rejoined = entries.iter().find(|e| e["action"] == "rejoined").unwrap();
    assert_eq!(
        (rejoined["actor"].as_str(), rejoined["detail"].as_str()),
        (Some("Ana's new phone"), Some("viewer"))
    );
    // The People list doesn't say whose account a phone has.
    let list = h.call(Method::GET, "/v1/devices", Some(&owner), None).await.1;
    assert!(!list.to_string().contains(ANA));

    // The old phone goes: the new one still says whose it is.
    let before = h.cloud.calls("PUT", "/v1/homes/link").len();
    let (status, _) = h.call(Method::DELETE, &path, Some(&owner), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(h.comes_back(ANA, "Ana's tablet", "a2").await.1["role"], "viewer");
    assert_eq!(h.cloud.calls("PUT", "/v1/homes/link").len(), before);
    // All of them: the account is nobody's, and the cloud hears it.
    let list = h.call(Method::GET, "/v1/devices", Some(&owner), None).await.1;
    for d in list["devices"].as_array().unwrap() {
        if d["name"].as_str().unwrap().starts_with("Ana") {
            let path = format!("/v1/devices/{}", d["id"].as_str().unwrap());
            h.call(Method::DELETE, &path, Some(&owner), None).await;
        }
    }
    let (status, err) = h.comes_back(ANA, "Again", "a3").await;
    assert_eq!(
        (status, err["error"]["code"].as_str()),
        (StatusCode::UNAUTHORIZED, Some("rejoin_refused"))
    );
    eventually("the cloud is told", || {
        let calls = h.cloud.calls("PUT", "/v1/homes/link");
        calls.len() > before && calls.last().unwrap().1["members"] == json!([])
    })
    .await;
}

/// Only the linked account's phone comes back as owner; unlinking forgets
/// everyone.
#[tokio::test]
async fn another_accounts_owner_comes_back_as_admin_and_unlinking_forgets_all() {
    let h = hub().await;
    let owner = h.pair("Owner phone").await;
    let kim = h.pair("Kim's phone").await;
    h.link(&owner).await;
    assert_eq!(h.give_account(&kim, &format!("member:{KIM}")).await.0, StatusCode::OK);
    let kim_id = h.device_id(&kim).await;
    let path = format!("/v1/devices/{kim_id}");
    let (status, _) = h.call(Method::PATCH, &path, Some(&owner), Some(json!({ "role": "owner" }))).await;
    assert_eq!(status, StatusCode::OK);
    let (status, back) = h.comes_back(KIM, "Kim's new phone", "k1").await;
    assert_eq!((status, back["role"].as_str()), (StatusCode::OK, Some("admin")), "{back}");
    let me = h.call(Method::GET, "/v1/devices/current", Some(&kim), None).await.1;
    assert_eq!(me["role"], "owner");

    // The linked account is still the owner's way back.
    let (_, first) = h.comes_back(ACCOUNT, "Owner's new phone", "o1").await;
    assert_eq!(first["role"], "owner");
    let boss = first["token"].as_str().unwrap().to_string();
    let mine = h.call(Method::GET, "/v1/me/account", Some(&boss), None).await.1;
    assert_eq!(mine["accountId"], ACCOUNT);

    let (status, _) = h.call(Method::DELETE, "/v1/hub/account", Some(&boss), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let after = h.call(Method::GET, "/v1/me/account", Some(&kim), None).await.1;
    assert_eq!(after, json!({ "linked": false }));
}

/// The hub moves to another account: everyone's phone says whose it is
/// again, the last account's too, which is one of the others now.
#[tokio::test]
async fn a_hub_moved_to_another_account_asks_whose_phones_these_are_again() {
    let h = hub().await;
    let owner = h.pair("Owner phone").await;
    let ana = h.pair("Ana's phone").await;
    h.link(&owner).await;
    assert_eq!(h.give_account(&owner, &format!("member:{ACCOUNT}")).await.0, StatusCode::OK);
    assert_eq!(h.give_account(&ana, &format!("member:{ANA}")).await.0, StatusCode::OK);
    // The same account again changes nothing.
    h.link(&owner).await;
    let theirs = h.call(Method::GET, "/v1/me/account", Some(&ana), None).await.1;
    assert_eq!(theirs["accountId"], ANA);

    let ticket = json!({ "ticket": format!("link:{KIM}") });
    let (status, _) = h.call(Method::PUT, "/v1/hub/account", Some(&owner), Some(ticket)).await;
    assert_eq!(status, StatusCode::OK);
    for phone in [&owner, &ana] {
        let mine = h.call(Method::GET, "/v1/me/account", Some(phone), None).await.1;
        assert_eq!(mine, json!({ "linked": true }));
    }
    assert_eq!(h.comes_back(ACCOUNT, "Too soon", "m1").await.0, StatusCode::UNAUTHORIZED);
    // Said again: back, but never as owner by the old link.
    assert_eq!(h.give_account(&owner, &format!("member:{ACCOUNT}")).await.0, StatusCode::OK);
    let (status, back) = h.comes_back(ACCOUNT, "New phone", "m2").await;
    assert_eq!((status, back["role"].as_str()), (StatusCode::OK, Some("admin")), "{back}");
}

/// Access requests (ADR 0107): owners and admins with push hear "Wants to
/// join"; a rejoin as owner still pairs at once, and the new owner answers
/// the request (the rest: `tests/pair_requests.rs`).
#[tokio::test]
async fn an_access_request_is_pushed_and_a_rejoin_still_pairs_at_once() {
    let h = hub().await;
    let owner = h.pair("Old phone").await;
    let member = h.pair("Kid tablet").await;
    let seed = [7u8; 32];
    let x25519 = camstead_alerts::push::public_key(&seed).unwrap();
    for (token, fcm) in [(&owner, "tok-owner"), (&member, "tok-member")] {
        let push = json!({ "provider": "fcm", "token": fcm, "publicKey": x25519 });
        let (status, _) = h.call(Method::PUT, "/v1/devices/current/push", Some(token), Some(push)).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }

    // A phone asks with the hub's console code.
    let uri = api::new_pairing_code(&h.state, None).unwrap().uri;
    let code = uri.split("&c=").nth(1).unwrap().split('&').next().unwrap().to_string();
    let asking_token = camstead_hub::pairing::random_secret();
    let ask = json!({ "code": code, "deviceName": "Pixel 9", "platform": "android", "publicKey": device_key(),
                      "requests": 1, "tokenHash": camstead_hub::pairing::hash_secret(&asking_token) });
    let (status, asked) = h.call(Method::POST, "/v1/pair", None, Some(ask)).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{asked}");
    let hub_id = h.state.identity.hub_id.clone();
    eventually("a notice to the owner", || !h.cloud.calls("POST", "/v1/relay/push").is_empty()).await;
    let push = h.cloud.calls("POST", "/v1/relay/push").remove(0).1;
    let messages = push["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 1, "owners and admins only: {push}");
    assert_eq!(
        (messages[0]["token"].as_str(), messages[0]["collapseKey"].as_str()),
        (Some("tok-owner"), Some(format!("notice-{hub_id}").as_str()))
    );
    let plain = camstead_alerts::push::decrypt(&seed, &hub_id, messages[0]["ciphertext"].as_str().unwrap()).unwrap();
    let plain: Value = serde_json::from_slice(&plain).unwrap();
    assert_eq!(
        (plain["kind"].as_str(), plain["notice"].as_str(), plain["title"].as_str()),
        (Some("notice"), Some("pairRequest"), Some("Wants to join"))
    );
    assert_eq!(plain["deviceName"], "Pixel 9");

    // Rejoining as owner from home pairs at once, beside the request.
    h.link(&owner).await;
    let dpk = device_key();
    let token = h.token(&claims(&hub_id, h.clock.now(), &dpk, "jti-beside-a-request"));
    let (status, paired) = h
        .send(Call {
            method: Method::POST,
            path: "/v1/rejoin",
            token: None,
            body: Some(json!({ "token": token, "deviceName": "New phone", "platform": "ios", "publicKey": dpk })),
            from: Some(HOME_PHONE),
            tunnel: false,
        })
        .await;
    assert_eq!((status, paired["role"].as_str()), (StatusCode::OK, Some("owner")), "{paired}");
    let new_owner = paired["token"].as_str().unwrap();
    let id = asked["requestId"].as_str().unwrap();
    let (status, list) = h.call(Method::GET, "/v1/pair/requests", Some(new_owner), None).await;
    assert_eq!((status, list["requests"][0]["id"].as_str()), (StatusCode::OK, Some(id)));
    let (status, device) = h
        .call(
            Method::POST,
            &format!("/v1/pair/requests/{id}/approve"),
            Some(new_owner),
            Some(json!({ "role": "viewer" })),
        )
        .await;
    assert_eq!((status, device["role"].as_str()), (StatusCode::CREATED, Some("viewer")));
}

#[tokio::test]
async fn a_wider_home_network_can_be_given() {
    let h = hub().await;
    assert!(!h.state.homes.is_home("192.168.7.9".parse().unwrap(), &[IpAddr::V4(HUB_LAN)]));
    let wide = [camstead_hub::net::Cidr::parse("192.168.0.0/16").unwrap()];
    assert!(camstead_hub::net::is_home(
        "192.168.7.9".parse().unwrap(),
        &[IpAddr::V4(HUB_LAN)],
        &wide
    ));
}

// ---------------------------------------------------------------- claims

#[tokio::test]
async fn claims_when_adding_and_removing_cameras() {
    let h = hub().await;
    let owner = h.pair("Owner phone").await;
    let hash = |host: &str| camstead_hub::claims::camera_hash("fake", &format!("sn-{host}"));

    // Claimed (here): added, the cloud saw only the hash and the name.
    let (status, cam) = h.add(&owner, "192.168.1.50", CAMERA_PASSWORD, false).await;
    assert_eq!(status, StatusCode::CREATED, "{cam}");
    let sent = h.cloud.calls("POST", "/v1/homes/claims").last().unwrap().1.clone();
    assert_eq!(
        sent,
        json!({ "camera": hash("192.168.1.50"), "cameraName": "Front Door", "reset": false })
    );
    assert!(!sent.to_string().contains("sn-192"), "the serial stays on the hub");

    // Another home's: nothing added, the ticket to ask to join.
    h.cloud
        .claims
        .lock()
        .unwrap()
        .insert(hash("192.168.1.51"), json!({ "state": "elsewhere", "ask": "ask-ticket" }));
    let (status, err) = h.add(&owner, "192.168.1.51", CAMERA_PASSWORD, false).await;
    assert_eq!((status, err["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("claimed")));
    assert_eq!(err["error"]["claim"]["ask"], "ask-ticket");
    assert_eq!(
        h.call(Method::GET, "/v1/cameras", Some(&owner), None).await.1["cameras"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // Taking over needs the factory login.
    let before = h.cloud.calls("POST", "/v1/homes/claims").len();
    let (status, err) = h.add(&owner, "192.168.1.51", CAMERA_PASSWORD, true).await;
    assert_eq!((status, err["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("not_reset")));
    assert_eq!(h.cloud.calls("POST", "/v1/homes/claims").len(), before, "nothing asked");
    h.cloud
        .claims
        .lock()
        .unwrap()
        .insert(hash("10.0.0.66"), json!({ "state": "takenOver" }));
    let (status, cam) = h.add(&owner, "10.0.0.66", "", true).await;
    assert_eq!(status, StatusCode::CREATED, "{cam}");
    assert_eq!(h.cloud.calls("POST", "/v1/homes/claims").last().unwrap().1["reset"], true);
    let entries = h.audit(&owner).await;
    assert!(entries.iter().any(|e| e["action"] == "cameraAdded" && e["detail"] == "takeOver"));

    // A camera without a serial isn't claimed.
    let before = h.cloud.calls("POST", "/v1/homes/claims").len();
    assert_eq!(h.add(&owner, "10.0.0.99", CAMERA_PASSWORD, false).await.0, StatusCode::CREATED);
    assert_eq!(h.cloud.calls("POST", "/v1/homes/claims").len(), before);

    // Removing releases the claim.
    let id = cam["id"].as_str().unwrap();
    assert_eq!(
        h.call(Method::DELETE, &format!("/v1/cameras/{id}"), Some(&owner), None).await.0,
        StatusCode::NO_CONTENT
    );
    let path = format!("/v1/homes/claims/{}", hash("10.0.0.66"));
    eventually("the claim released", || h.cloud.calls("DELETE", &path).len() == 1).await;
    assert_eq!(*h.cloud.bad_signatures.lock().unwrap(), 0);
}

#[tokio::test]
async fn a_placeholder_serial_is_never_claimed_or_released() {
    let h = hub_with(Setup {
        camstead: false,
        ..Setup::default()
    })
    .await;
    let owner = h.pair("Owner phone").await;
    let hash = |serial: &str| camstead_hub::claims::camera_hash("fake", serial);
    // Not linked yet: both cameras are added, nothing is said to the cloud.
    let (status, zeros) = h.add(&owner, "10.0.0.7", CAMERA_PASSWORD, false).await;
    assert_eq!(status, StatusCode::CREATED, "{zeros}");
    assert_eq!(h.add(&owner, "192.168.1.50", CAMERA_PASSWORD, false).await.0, StatusCode::CREATED);
    assert!(h.cloud.calls.lock().unwrap().is_empty());
    // Linked: only the real serial is claimed (claim_all).
    h.link(&owner).await;
    eventually("the real camera claimed", || !h.cloud.calls("POST", "/v1/homes/claims").is_empty()).await;
    // Another home "holds" the placeholder: adding the camera still works,
    // and the cloud isn't asked.
    h.cloud
        .claims
        .lock()
        .unwrap()
        .insert(hash("UNKNOWN"), json!({ "state": "elsewhere", "ask": "ask-ticket" }));
    let (status, unknown) = h.add(&owner, "10.0.0.8", CAMERA_PASSWORD, false).await;
    assert_eq!(status, StatusCode::CREATED, "{unknown}");
    // Removing them releases nothing.
    for cam in [&zeros, &unknown] {
        let id = cam["id"].as_str().unwrap();
        assert_eq!(
            h.call(Method::DELETE, &format!("/v1/cameras/{id}"), Some(&owner), None).await.0,
            StatusCode::NO_CONTENT
        );
    }
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let asked: Vec<String> = h
        .cloud
        .calls("POST", "/v1/homes/claims")
        .iter()
        .map(|(_, b)| b["camera"].as_str().unwrap().to_string())
        .collect();
    // Once or more: a link refresh claims again what is here.
    let real = hash("sn-192.168.1.50");
    assert!(asked.iter().all(|c| *c == real), "only the real serial was asked: {asked:?}");
    assert!(h.cloud.calls("DELETE", "/v1/homes/claims/").is_empty(), "nothing released");
}

#[tokio::test]
async fn an_unreachable_cloud_never_blocks_a_camera() {
    let h = hub_with(Setup {
        cloud_down: true,
        ..Setup::default()
    })
    .await;
    let owner = h.pair("Owner phone").await;
    assert_eq!(h.add(&owner, "192.168.1.50", CAMERA_PASSWORD, false).await.0, StatusCode::CREATED);
}

#[tokio::test]
async fn a_home_only_hub_that_isnt_linked_tells_the_cloud_nothing() {
    let h = hub_with(Setup {
        camstead: false,
        ..Setup::default()
    })
    .await;
    let owner = h.pair("Owner phone").await;
    assert_eq!(h.add(&owner, "192.168.1.50", CAMERA_PASSWORD, false).await.0, StatusCode::CREATED);
    assert!(h.cloud.calls.lock().unwrap().is_empty());
    // Linked, it claims (the existing camera too).
    h.link(&owner).await;
    eventually("claimed after linking", || !h.cloud.calls("POST", "/v1/homes/claims").is_empty()).await;
}

#[tokio::test]
async fn approving_a_request_to_join_makes_a_sealed_scoped_invite() {
    let h = hub().await;
    let owner = h.pair("Owner phone").await;
    let (_, cam) = h.add(&owner, "192.168.1.50", CAMERA_PASSWORD, false).await;
    let (_, other) = h.add(&owner, "192.168.1.52", CAMERA_PASSWORD, false).await;
    let seed = [9u8; 32];
    let asker = camstead_alerts::push::public_key(&seed).unwrap();
    h.cloud.joins.lock().unwrap().insert(
        "req1".into(),
        json!({ "id": "req1", "camera": camstead_hub::claims::camera_hash("fake", "sn-192.168.1.50"),
                "publicKey": asker, "deviceName": "Sam's Pixel", "state": "pending" }),
    );
    // Not linked: no account to approve for.
    let (status, err) = h
        .call(Method::POST, "/v1/join-requests/req1/approve", Some(&owner), Some(json!({})))
        .await;
    assert_eq!((status, err["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("not_linked")));
    h.link(&owner).await;
    assert_eq!(
        h.call(Method::POST, "/v1/join-requests/nope/approve", Some(&owner), Some(json!({})))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        h.call(
            Method::POST,
            "/v1/join-requests/req1/approve",
            Some(&owner),
            Some(json!({ "role": "admin" }))
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    let (status, body) = h
        .call(Method::POST, "/v1/join-requests/req1/approve", Some(&owner), Some(json!({})))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    let (path, left) = h.cloud.calls("POST", "/v1/homes/join-requests/").remove(0);
    assert_eq!(path, "/v1/homes/join-requests/req1/invite");
    let sealed = left["invite"].as_str().unwrap();
    assert!(!sealed.contains("camstead://"), "the cloud gets it sealed");
    let uri = String::from_utf8(camstead_alerts::push::decrypt(&seed, "camstead-join:req1", sealed).unwrap()).unwrap();
    assert!(uri.starts_with("camstead://pair?"), "{uri}");

    // The asker pairs with it: a viewer who sees that camera only.
    let code = uri.split("&c=").nth(1).unwrap().split('&').next().unwrap();
    let (status, paired) = h
        .call(
            Method::POST,
            "/v1/pair",
            None,
            Some(json!({ "code": code, "deviceName": "Sam's Pixel", "platform": "android" })),
        )
        .await;
    assert_eq!((status, paired["role"].as_str()), (StatusCode::OK, Some("viewer")));
    let sam = paired["token"].as_str().unwrap();
    let cams = h.call(Method::GET, "/v1/cameras", Some(sam), None).await.1;
    let ids: Vec<&str> = cams["cameras"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec![cam["id"].as_str().unwrap()]);
    assert_ne!(ids[0], other["id"].as_str().unwrap());
    let entries = h.audit(&owner).await;
    assert!(
        entries
            .iter()
            .any(|e| e["action"] == "joinApproved" && e["subject"] == "Front Door" && e["detail"] == "viewer")
    );

    // A request for a camera that isn't here.
    h.cloud.joins.lock().unwrap().insert(
        "req2".into(),
        json!({ "id": "req2", "camera": "not-here", "publicKey": asker, "deviceName": "x", "state": "pending" }),
    );
    assert_eq!(
        h.call(Method::POST, "/v1/join-requests/req2/approve", Some(&owner), Some(json!({})))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
}

// ---------------------------------------------------------------- backups

fn backup_key() -> String {
    URL_SAFE_NO_PAD.encode([42u8; 32])
}

#[tokio::test]
async fn backups_are_sealed_and_need_the_plan() {
    let h = hub().await;
    let owner = h.pair("Owner phone").await;
    let member = h.pair("Kid tablet").await;
    assert_eq!(h.add(&owner, "192.168.1.50", CAMERA_PASSWORD, false).await.0, StatusCode::CREATED);
    let (status, body) = h.call(Method::GET, "/v1/hub/backup", Some(&owner), None).await;
    assert_eq!(
        (status, &body),
        (
            StatusCode::OK,
            &json!({ "enabled": false, "keyId": null, "lastAt": null, "lastError": null, "available": true })
        )
    );
    assert_eq!(
        h.call(Method::GET, "/v1/hub/backup", Some(&member), None).await.0,
        StatusCode::FORBIDDEN
    );
    // On needs a key.
    assert_eq!(
        h.call(Method::PUT, "/v1/hub/backup", Some(&owner), Some(json!({ "enabled": true })))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    // Not linked.
    let (status, body) = h
        .call(
            Method::PUT,
            "/v1/hub/backup",
            Some(&owner),
            Some(json!({ "enabled": true, "key": backup_key() })),
        )
        .await;
    assert_eq!((status, body["lastError"].as_str()), (StatusCode::OK, Some("not_linked")));
    assert_eq!(body["keyId"], camstead_hub::backup::key_id(&[42u8; 32]));
    // Linked, on the free plan.
    h.link(&owner).await;
    *h.cloud.backup_status.lock().unwrap() = 403;
    let (_, body) = h.call(Method::POST, "/v1/hub/backup/now", Some(&owner), None).await;
    assert_eq!(body["lastError"], "plan_required");
    // With Plus.
    *h.cloud.backup_status.lock().unwrap() = 200;
    let (status, body) = h.call(Method::POST, "/v1/hub/backup/now", Some(&owner), None).await;
    assert_eq!(
        (status, body["lastError"].clone(), body["lastAt"].as_str()),
        (StatusCode::OK, Value::Null, Some("2026-10-12T16:00:00.000Z"))
    );

    // What the cloud got: sealed, nothing in clear.
    let (_, upload) = h.cloud.calls("PUT", "/v1/homes/backup").pop().unwrap();
    assert_eq!(upload["keyId"], camstead_hub::backup::key_id(&[42u8; 32]));
    assert_eq!((upload["hubName"].as_str(), upload["cameras"].as_u64()), (Some("Home"), Some(1)));
    let raw = upload.to_string();
    let pkcs8 = URL_SAFE_NO_PAD.encode(std::fs::read(h.dir.join("identity.pk8")).unwrap());
    for secret in [CAMERA_PASSWORD, &pkcs8, "BEGIN PRIVATE KEY", &backup_key()] {
        assert!(!raw.contains(secret), "the cloud saw {secret}");
    }
    let plain = camstead_hub::backup::open(&[42u8; 32], &h.state.identity.hub_id, upload["sealed"].as_str().unwrap()).unwrap();
    let plain = String::from_utf8(plain).unwrap();
    assert!(plain.contains(CAMERA_PASSWORD), "the backup has the camera's password");
    assert!(!plain.contains(&backup_key()), "but never its own key");

    // Off.
    let (_, body) = h
        .call(Method::PUT, "/v1/hub/backup", Some(&owner), Some(json!({ "enabled": false })))
        .await;
    assert_eq!(body["enabled"], false);
    assert_eq!(
        h.call(Method::POST, "/v1/hub/backup/now", Some(&owner), None).await.0,
        StatusCode::CONFLICT
    );
}

#[tokio::test]
async fn a_backup_restores_onto_a_new_hub() {
    // The old hub: a camera, two phones, linked, backed up.
    let old = hub().await;
    let owner = old.pair("Owner phone").await;
    let member = old.pair("Kid tablet").await;
    let (_, cam) = old.add(&owner, "192.168.1.50", CAMERA_PASSWORD, false).await;
    old.link(&owner).await;
    let key = backup_key();
    let (_, body) = old
        .call(
            Method::PUT,
            "/v1/hub/backup",
            Some(&owner),
            Some(json!({ "enabled": true, "key": key })),
        )
        .await;
    assert_eq!(body["lastError"], Value::Null, "{body}");
    let sealed = old.cloud.calls("PUT", "/v1/homes/backup").pop().unwrap().1["sealed"].clone();
    let old_id = old.state.identity.hub_id.clone();

    // A new hub, paired by the owner's new phone.
    let new = hub().await;
    let phone = new.pair("New phone").await;
    let restore = json!({ "hubId": old_id, "sealed": sealed, "key": key });
    // The wrong key, another hub's id: refused.
    let (status, err) = new
        .call(
            Method::POST,
            "/v1/hub/restore",
            Some(&phone),
            Some(json!({ "hubId": old_id, "sealed": sealed, "key": URL_SAFE_NO_PAD.encode([1u8; 32]) })),
        )
        .await;
    assert_eq!(
        (status, err["error"]["code"].as_str()),
        (StatusCode::BAD_REQUEST, Some("bad_backup"))
    );
    let (status, _) = new
        .call(
            Method::POST,
            "/v1/hub/restore",
            Some(&phone),
            Some(json!({ "hubId": new.state.identity.hub_id, "sealed": sealed, "key": key })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, answer) = new.call(Method::POST, "/v1/hub/restore", Some(&phone), Some(restore.clone())).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(answer["hub"]["id"], old_id.as_str());
    assert_eq!(answer["hub"]["publicKey"], old.state.identity.public_key);
    assert_eq!(answer["certFingerprint"], old.state.identity.cert_fingerprint);
    assert_eq!(
        (answer["role"].as_str(), answer["hub"]["cameraCount"].as_u64()),
        (Some("owner"), Some(1))
    );
    eventually("a restart asked", || new.state.backups.restart.requested()).await;
    assert!(new.dir.join(camstead_hub::backup::STAGED_FILE).exists());

    // The restart: the same data folder, opened again.
    let restarted = hub_with(Setup {
        dir: Some(new.dir.clone()),
        ..Setup::default()
    })
    .await;
    assert!(!restarted.dir.join(camstead_hub::backup::STAGED_FILE).exists(), "applied once");
    assert_eq!(restarted.state.identity.hub_id, old_id);
    assert_eq!(restarted.state.identity.public_key, old.state.identity.public_key);
    assert_eq!(restarted.state.identity.cert_fingerprint, old.state.identity.cert_fingerprint);
    let token = answer["token"].as_str().unwrap();
    let me = restarted.call(Method::GET, "/v1/devices/current", Some(token), None).await.1;
    assert_eq!((me["role"].as_str(), me["name"].as_str()), (Some("owner"), Some("New phone")));
    // The old phones still work; the old owner is an admin now.
    assert_eq!(
        restarted.call(Method::GET, "/v1/devices/current", Some(&owner), None).await.1["role"],
        "admin"
    );
    assert_eq!(
        restarted.call(Method::GET, "/v1/devices/current", Some(&member), None).await.1["role"],
        "member"
    );
    // The fresh hub's own pairing is gone.
    assert_eq!(
        restarted.call(Method::GET, "/v1/devices/current", Some(&phone), None).await.0,
        StatusCode::UNAUTHORIZED
    );
    let cams = restarted.call(Method::GET, "/v1/cameras", Some(token), None).await.1;
    assert_eq!(cams["cameras"][0]["id"], cam["id"]);
    let stored = restarted.state.store.cameras().unwrap();
    assert_eq!(stored[0].password, CAMERA_PASSWORD);
    assert!(restarted.state.homes.link().is_some(), "still linked");
    let backup = restarted.call(Method::GET, "/v1/hub/backup", Some(token), None).await.1;
    assert_eq!(
        (backup["enabled"].as_bool(), backup["keyId"].clone()),
        (Some(true), json!(camstead_hub::backup::key_id(&[42u8; 32])))
    );
    let entries = restarted.audit(token).await;
    let restored = entries.iter().find(|e| e["action"] == "restored").expect("restored in the log");
    assert_eq!(restored["actor"], "New phone");

    // A hub with cameras isn't restored over.
    let (status, err) = old.call(Method::POST, "/v1/hub/restore", Some(&owner), Some(restore.clone())).await;
    assert_eq!((status, err["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("not_fresh")));
    // The hub inside the app can't restart.
    let app_hub = hub_with(Setup {
        can_restart: false,
        ..Setup::default()
    })
    .await;
    let p = app_hub.pair("Phone").await;
    let (status, err) = app_hub.call(Method::POST, "/v1/hub/restore", Some(&p), Some(restore)).await;
    assert_eq!((status, err["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("unsupported")));
}

// ---------------------------------------------------------------- history

#[tokio::test]
async fn alerts_go_to_the_cloud_history_sealed_and_pause_without_the_plan() {
    let h = hub().await;
    let owner = h.pair("Owner phone").await;
    let member = h.pair("Kid tablet").await;
    let (_, cam) = h.add(&owner, "192.168.1.50", CAMERA_PASSWORD, false).await;
    let (status, access) = h.call(Method::GET, "/v1/hub/history", Some(&owner), None).await;
    assert_eq!(
        (status, access["days"].as_u64(), access["enabled"].as_bool()),
        (StatusCode::OK, Some(1), Some(false)),
        "a day until the cloud says"
    );
    assert_eq!(
        h.call(Method::GET, "/v1/hub/history", Some(&member), None).await.0,
        StatusCode::FORBIDDEN
    );
    let key = URL_SAFE_NO_PAD.decode(access["key"].as_str().unwrap()).unwrap();
    assert_eq!(access["stream"], camstead_hub::history::stream_of(&key));
    // The key stays.
    assert_eq!(
        h.call(Method::GET, "/v1/hub/history", Some(&owner), None).await.1["key"],
        access["key"]
    );

    let client = camstead_hub::push::PushClient::following(
        h.state.cloud.subscribe(),
        Arc::clone(&h.state.identity),
        Arc::clone(&h.state.store),
        h.clock.clone() as Arc<dyn Clock>,
    )
    .unwrap()
    .with_history(Arc::clone(&h.state.history));
    let camera: Camera = serde_json::from_value(cam.clone()).unwrap();
    let event = |id: &str| Event {
        id: id.into(),
        camera_id: camera.id.clone(),
        kind: Detection::Person,
        started_at: h.clock.now(),
        ended_at: None,
        has_snapshot: false,
        has_clip: false,
        clip_id: None,
        ai: None,
    };
    // Not linked: nothing goes.
    client.send(&camera, &event("e0")).await.unwrap();
    h.link(&owner).await;
    assert_eq!(h.call(Method::GET, "/v1/hub/history", Some(&owner), None).await.1["enabled"], true);
    client.send(&camera, &event("e1")).await.unwrap();
    eventually("an entry", || h.cloud.calls("POST", "/v1/homes/history").len() == 1).await;
    let (_, upload) = h.cloud.calls("POST", "/v1/homes/history").remove(0);
    assert_eq!(upload["stream"], access["stream"]);
    let entry = &upload["entries"][0];
    assert_eq!(
        (entry["id"].as_str(), entry["at"].as_str()),
        (Some("e1"), Some("2026-10-12T16:00:00.000Z"))
    );
    assert!(!upload.to_string().contains("Front Door"), "sealed");
    let plain = camstead_hub::history::open(&key, &h.state.identity.hub_id, "e1", entry["sealed"].as_str().unwrap()).unwrap();
    let plain: Value = serde_json::from_slice(&plain).unwrap();
    assert_eq!(
        (plain["kind"].as_str(), plain["cameraName"].as_str()),
        (Some("event"), Some("Front Door"))
    );
    assert!(plain.get("picture").is_none());
    // A cloud from before free history answers 204 only for Plus.
    eventually("thirty days", || h.state.history.days() == 30).await;

    // The plan doesn't include it: an hour's pause.
    *h.cloud.history_status.lock().unwrap() = 403;
    client.send(&camera, &event("e2")).await.unwrap();
    eventually("the refusal", || h.cloud.calls("POST", "/v1/homes/history").len() == 2).await;
    eventually("paused", || !h.state.history.enabled()).await;
    *h.cloud.history_status.lock().unwrap() = 204;
    client.send(&camera, &event("e3")).await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(h.cloud.calls("POST", "/v1/homes/history").len(), 2, "paused");
    h.clock.advance(chrono::Duration::minutes(59));
    assert!(!h.state.history.enabled());
    h.clock.advance(chrono::Duration::minutes(1));
    client.send(&camera, &event("e4")).await.unwrap();
    eventually("uploads again", || h.cloud.calls("POST", "/v1/homes/history").len() == 3).await;
    // The cloud says how many days the plan keeps: free keeps one.
    *h.cloud.history_status.lock().unwrap() = 200;
    client.send(&camera, &event("e5")).await.unwrap();
    eventually("a free upload", || h.cloud.calls("POST", "/v1/homes/history").len() == 4).await;
    eventually("one day", || h.state.history.days() == 1).await;
    assert_eq!(h.call(Method::GET, "/v1/hub/history", Some(&owner), None).await.1["days"], 1);
    assert_eq!(*h.cloud.bad_signatures.lock().unwrap(), 0);
}

// ---------------------------------------------------------------- the owner's plan

/// Bought while linked: the app makes the hub ask, and everything the hub
/// keeps from the plan follows, a backup refused without one included.
#[tokio::test]
async fn a_plan_bought_after_linking_is_used_at_once() {
    let h = hub().await;
    let owner = h.pair("Owner phone").await;
    *h.cloud.backup_status.lock().unwrap() = 403;
    h.link(&owner).await;
    let (_, body) = h
        .call(
            Method::PUT,
            "/v1/hub/backup",
            Some(&owner),
            Some(json!({ "enabled": true, "key": backup_key() })),
        )
        .await;
    assert_eq!(body["lastError"], "plan_required");
    let plans = || h.cloud.calls("GET", "/v1/homes/plan").len();
    let recordings = || h.cloud.calls("POST", "/v1/recording/hub").len();
    eventually("the plan asked for after linking", || plans() >= 1 && recordings() >= 1).await;
    tokio::time::sleep(Duration::from_millis(100)).await;

    *h.cloud.backup_status.lock().unwrap() = 200;
    let (asked, recorded) = (plans(), recordings());
    let (status, _) = h.call(Method::POST, "/v1/cloud-recording/refresh", Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(recordings() > recorded, "asked before it answered");
    eventually("the plan asked again", || plans() > asked).await;
    let store = Arc::clone(&h.state.store);
    eventually("backed up", || store.meta("backup_last_error").unwrap().is_none()).await;
    assert!(store.meta("backup_last_at").unwrap().is_some());
}

/// Bought where no app is near the hub (the website, a renewal, a refund):
/// the cloud's notice on the rendezvous makes the hub ask for its plan and
/// all that follows it at once. Each reconnection asks for the plan once
/// (a notice sent meanwhile was lost), and for the rest only when the plan
/// isn't the one the hub had. A frame it doesn't know changes nothing.
#[tokio::test]
async fn the_clouds_plan_notice_and_each_reconnection_ask_at_once() {
    let h = hub().await;
    let owner = h.pair("Owner phone").await;
    eventually("on the rendezvous", || h.cloud.hellos() == 1).await;
    h.link(&owner).await;
    let plans = || h.cloud.calls("GET", "/v1/homes/plan").len();
    let recordings = || h.cloud.calls("POST", "/v1/recording/hub").len();
    eventually("asked after linking", || plans() >= 1 && recordings() >= 1).await;
    tokio::time::sleep(Duration::from_millis(200)).await;

    let (asked, recorded) = (plans(), recordings());
    h.cloud.say(r#"{"type":"plan"}"#);
    eventually("asked at once", || plans() > asked && recordings() > recorded).await;

    // Reconnected, the same plan: the plan asked once, nothing else.
    tokio::time::sleep(Duration::from_millis(200)).await;
    let (asked, recorded) = (plans(), recordings());
    h.cloud.say("kick");
    eventually("back on the rendezvous", || h.cloud.hellos() == 2).await;
    eventually("the plan asked", || plans() > asked).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(recordings(), recorded, "the same plan: nothing else asked");

    // Bought while it was away: the reconnection finds another plan.
    *h.cloud.plan.lock().unwrap() = Some(json!({ "plan": "plus", "state": "active", "ai": true, "aiEventsPerDay": 500 }));
    h.cloud.say("kick");
    eventually("back again", || h.cloud.hellos() == 3).await;
    eventually("all that follows the plan asked", || recordings() > recorded).await;
    eventually("Cloud AI on the hub", || h.state.homes.plan.ai(h.clock.now())).await;

    // A frame from a later cloud: ignored, the connection kept.
    h.cloud.say(r#"{"type":"something-new","x":1}"#);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(h.cloud.hellos(), 3, "no reconnection");
}

/// Bought where no app could tell the hub (the website): the cloud's answer
/// to the next alert keeps it another number of days, so the hub asks.
#[tokio::test]
async fn a_plan_bought_elsewhere_shows_in_the_next_alert() {
    let h = hub().await;
    let owner = h.pair("Owner phone").await;
    h.link(&owner).await;
    let recordings = || h.cloud.calls("POST", "/v1/recording/hub").len();
    let plans = || h.cloud.calls("GET", "/v1/homes/plan").len();
    eventually("asked after linking", || plans() >= 1 && recordings() >= 1).await;
    let at = h.clock.now();
    // Free: a day, as the hub thought. Nothing to ask.
    *h.cloud.history_status.lock().unwrap() = 200;
    assert!(h.state.history.upload("e1", at, "{}").await);
    tokio::time::sleep(Duration::from_millis(200)).await;
    let (recorded, asked) = (recordings(), plans());
    assert!(h.state.history.upload("e2", at, "{}").await);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!((recordings(), plans()), (recorded, asked), "the same plan");
    // Thirty days: another plan.
    *h.cloud.history_status.lock().unwrap() = 204;
    assert!(h.state.history.upload("e3", at, "{}").await);
    eventually("asked again", || recordings() > recorded && plans() > asked).await;
}
