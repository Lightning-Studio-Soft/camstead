//! A fake Roborock cloud and its vacuums (feature `fake`) for tests, the
//! example and QA, shaped from go2rtc's and python-roborock's clients:
//!
//! - the cloud's HTTP API: `getUrlByEmail`, `sendEmailCode` (the code is
//!   [`CODE`]), `loginWithCode` (a wrong code `2018`), `getHomeDetail`
//!   with the token, `/user/homes/{id}` with its Hawk signature checked;
//! - its MQTT broker over TLS behind its own authority (the login derived
//!   from `rriot` checked), with the vacuums behind it: each answers the
//!   camera's commands in "1.0" messages sealed with its local key; its
//!   camera is `camstead_cloudkeys::webrtc::sender`'s test pattern and tone
//!   answering the hub's offer, its answer and candidates given out when
//!   polled ("retry" first). Every command a vacuum gets is kept, so tests
//!   can check none would move it; a vacuum without a camera answers its
//!   commands with an error.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use base64::Engine as _;
use bytes::Bytes;
use camstead_cloudkeys::testing::Authority;
use camstead_cloudkeys::tls::MakerTrust;
use camstead_cloudkeys::webrtc::sender::{self, Counter, FromClient, Side, ToClient};
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio::net::TcpListener;
use tokio::sync::{mpsc, oneshot};

use crate::{crypto, mqtt};

pub const EMAIL: &str = "owner@example.com";
pub const CODE: &str = "123456";
/// The first vacuum's camera pattern, as digits.
pub const PATTERN: &str = "1235";
pub const DOMAIN: &str = "roborock.test";

const TOKEN: &str = "rr-fake-token-0001";
const RRIOT: (&str, &str, &str, &str) = ("fakeU1", "fakeS1secret", "fakeH1hmac", "fakeK1salt");
const HOME: u64 = 4_242_001;

#[derive(Debug, Clone)]
pub struct FakeVacuum {
    pub duid: String,
    pub name: String,
    pub local_key: String,
    pub product: String,
    pub camera: bool,
    pub pattern: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Options {
    pub vacuums: Vec<FakeVacuum>,
}

impl Default for Options {
    fn default() -> Self {
        let v = |duid: &str, name: &str, key: &str, product: &str, camera: bool, pattern: Option<&str>| FakeVacuum {
            duid: duid.into(),
            name: name.into(),
            local_key: key.into(),
            product: product.into(),
            camera,
            pattern: pattern.map(str::to_string),
        };
        Self {
            vacuums: vec![
                v("fakeDuidS7MaxV01", "Downstairs", "LocalKeyS7aaaaaa", "p-s7", true, Some(PATTERN)),
                v("fakeDuidQ7plus02", "Kitchen", "LocalKeyQ7bbbbbb", "p-q7", false, None),
                v("fakeDuidS8Ultra3", "Upstairs", "LocalKeyS8cccccc", "p-s8", true, None),
            ],
        }
    }
}

#[derive(Debug, Default, Clone)]
pub struct Stats {
    pub codes_sent: u32,
    pub logins: u32,
    pub wrong_codes: u32,
    pub home_reads: u32,
    pub hawk_refused: u32,
    pub mqtt_refused: u32,
    pub mqtt_connections: u32,
    /// Every command a vacuum got: (duid, method).
    pub methods: Vec<(String, String)>,
    pub previews: u32,
    pub stops: u32,
    pub frames: u64,
    pub sound: u64,
    /// The remote candidates the hub sent the vacuums.
    pub hub_candidates: Vec<String>,
}

#[derive(Default)]
struct Camera {
    client: Option<String>,
    answer: Option<String>,
    ice: Vec<String>,
    sdp_polls: u32,
    to_sender: Option<mpsc::Sender<FromClient>>,
    stop: Option<oneshot::Sender<()>>,
}

struct Shared {
    opts: Options,
    stats: Mutex<Stats>,
    /// The account's sign-in revoked: the broker refuses its login and
    /// drops its connections until a new code sign-in.
    revoked: std::sync::atomic::AtomicBool,
    kick: tokio::sync::watch::Sender<u64>,
    cameras: Mutex<HashMap<String, Camera>>,
    base: Mutex<String>,
    mqtt_url: Mutex<String>,
}

struct Count(Arc<Shared>);

impl Counter for Count {
    fn frames(&self, n: u64) {
        self.0.stats.lock().expect("poisoned").frames += n;
    }
    fn sound(&self, n: u64) {
        self.0.stats.lock().expect("poisoned").sound += n;
    }
}

pub struct FakeRoborock {
    pub http: SocketAddr,
    pub broker: SocketAddr,
    authority: Authority,
    shared: Arc<Shared>,
}

impl FakeRoborock {
    pub async fn start(opts: Options) -> Self {
        Self::start_on(
            "127.0.0.1:0".parse().expect("an address"),
            "127.0.0.1:0".parse().expect("an address"),
            opts,
        )
        .await
    }

    pub async fn start_on(http: SocketAddr, broker: SocketAddr, opts: Options) -> Self {
        let authority = Authority::new(DOMAIN);
        let shared = Arc::new(Shared {
            opts,
            stats: Mutex::new(Stats::default()),
            revoked: std::sync::atomic::AtomicBool::new(false),
            kick: tokio::sync::watch::Sender::new(0),
            cameras: Mutex::new(HashMap::new()),
            base: Mutex::new(String::new()),
            mqtt_url: Mutex::new(String::new()),
        });
        let http_l = TcpListener::bind(http).await.expect("the fake's port");
        let http = http_l.local_addr().expect("bound");
        let broker_l = TcpListener::bind(broker).await.expect("the broker's port");
        let broker = broker_l.local_addr().expect("bound");
        *shared.base.lock().expect("poisoned") = format!("http://{http}");
        *shared.mqtt_url.lock().expect("poisoned") = format!("ssl://{broker}");
        let app = Router::new()
            .route("/api/v1/getUrlByEmail", post(url_by_email))
            .route("/api/v1/sendEmailCode", post(send_code))
            .route("/api/v1/loginWithCode", post(login_with_code))
            .route("/api/v1/getHomeDetail", get(home_detail))
            .route("/user/homes/{id}", get(home))
            .with_state(Arc::clone(&shared));
        tokio::spawn(async move {
            let _ = axum::serve(http_l, app).await;
        });
        let acceptor = tokio_rustls::TlsAcceptor::from(authority.server_config());
        let s2 = Arc::clone(&shared);
        tokio::spawn(async move {
            while let Ok((tcp, _)) = broker_l.accept().await {
                let (acceptor, s) = (acceptor.clone(), Arc::clone(&s2));
                tokio::spawn(async move {
                    if let Ok(tls) = acceptor.accept(tcp).await {
                        let _ = serve_mqtt(tls, s).await;
                    }
                });
            }
        });
        Self {
            http,
            broker,
            authority,
            shared,
        }
    }

    /// The cloud's base address (every region).
    pub fn base(&self) -> String {
        self.shared.base.lock().expect("poisoned").clone()
    }

    /// What a client trusts for the broker's TLS.
    pub fn trust(&self) -> MakerTrust {
        self.authority.trust(DOMAIN)
    }

    pub fn ca_pem(&self) -> &str {
        &self.authority.ca_pem
    }

    pub fn stats(&self) -> Stats {
        self.shared.stats.lock().expect("poisoned").clone()
    }

    /// Another viewer (the Roborock app) on `duid`'s camera, or none.
    pub fn set_viewer(&self, duid: &str, client: Option<&str>) {
        self.shared.cameras.lock().expect("poisoned").entry(duid.into()).or_default().client = client.map(str::to_string);
    }

    /// Roborock revokes the account's sign-in (a password change, signed
    /// out of other devices): its broker connections drop, and its login
    /// is refused until the next code sign-in.
    pub fn revoke(&self) {
        self.shared.revoked.store(true, std::sync::atomic::Ordering::SeqCst);
        self.shared.kick.send_modify(|n| *n += 1);
    }

    /// Whether `duid`'s camera is on now.
    pub fn previewing(&self, duid: &str) -> bool {
        self.shared
            .cameras
            .lock()
            .expect("poisoned")
            .get(duid)
            .is_some_and(|c| c.client.is_some())
    }
}

fn ok(data: Value) -> axum::Json<Value> {
    axum::Json(json!({ "code": 200, "msg": "success", "data": data }))
}

fn fail(code: i64, msg: &str) -> axum::Json<Value> {
    axum::Json(json!({ "code": code, "msg": msg, "data": null }))
}

async fn url_by_email(State(s): State<Arc<Shared>>, Query(q): Query<HashMap<String, String>>) -> axum::Json<Value> {
    if q.get("email").map(|e| e.to_lowercase()) != Some(EMAIL.into()) {
        return fail(2008, "account does not exist");
    }
    let base = s.base.lock().expect("poisoned").clone();
    ok(json!({ "url": base, "country": "US", "countrycode": "1" }))
}

async fn send_code(State(s): State<Arc<Shared>>, headers: HeaderMap, Query(q): Query<HashMap<String, String>>) -> axum::Json<Value> {
    if headers.get("header_clientid").is_none() {
        return fail(1001, "missing client id");
    }
    if q.get("username").map(|e| e.to_lowercase()) != Some(EMAIL.into()) {
        return fail(2008, "account does not exist");
    }
    s.stats.lock().expect("poisoned").codes_sent += 1;
    ok(Value::Null)
}

async fn login_with_code(State(s): State<Arc<Shared>>, Query(q): Query<HashMap<String, String>>) -> axum::Json<Value> {
    if q.get("verifycode").map(String::as_str) != Some(CODE) {
        s.stats.lock().expect("poisoned").wrong_codes += 1;
        return fail(2018, "invalid code");
    }
    s.stats.lock().expect("poisoned").logins += 1;
    s.revoked.store(false, std::sync::atomic::Ordering::SeqCst);
    let (base, m) = (
        s.base.lock().expect("poisoned").clone(),
        s.mqtt_url.lock().expect("poisoned").clone(),
    );
    ok(json!({
        "uid": 1001, "token": TOKEN,
        "rriot": { "u": RRIOT.0, "s": RRIOT.1, "h": RRIOT.2, "k": RRIOT.3, "r": { "r": "US", "a": base, "m": m, "l": base } }
    }))
}

async fn home_detail(State(_s): State<Arc<Shared>>, headers: HeaderMap) -> axum::Json<Value> {
    if headers.get("authorization").and_then(|v| v.to_str().ok()) != Some(TOKEN) {
        return fail(2010, "invalid credentials");
    }
    ok(json!({ "id": 1, "name": "Home", "rrHomeId": HOME }))
}

async fn home(State(s): State<Arc<Shared>>, Path(id): Path<u64>, headers: HeaderMap) -> axum::Json<Value> {
    let path = format!("/user/homes/{id}");
    let auth = headers.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or_default();
    if id != HOME || !crypto::hawk_ok(auth, RRIOT.0, RRIOT.1, RRIOT.2, &path) {
        s.stats.lock().expect("poisoned").hawk_refused += 1;
        return axum::Json(json!({ "success": false, "msg": "invalid signature" }));
    }
    s.stats.lock().expect("poisoned").home_reads += 1;
    let devices: Vec<Value> = s
        .opts
        .vacuums
        .iter()
        .map(|v| json!({ "duid": v.duid, "name": v.name, "localKey": v.local_key, "productId": v.product, "online": true, "pv": "1.0", "fv": "02.16.12" }))
        .collect();
    let products = json!([
        { "id": "p-s7", "name": "Roborock S7 MaxV", "model": "roborock.vacuum.a27" },
        { "id": "p-q7", "name": "Roborock Q7+", "model": "roborock.vacuum.a40" },
        { "id": "p-s8", "name": "Roborock S8 MaxV Ultra", "model": "roborock.vacuum.a97" }
    ]);
    axum::Json(
        json!({ "success": true, "result": { "id": HOME, "name": "Home", "devices": devices, "receivedDevices": [], "products": products } }),
    )
}

fn read_str(b: &[u8], at: &mut usize) -> Option<String> {
    let n = usize::from(u16::from_be_bytes(b.get(*at..*at + 2)?.try_into().ok()?));
    *at += 2;
    let s = String::from_utf8_lossy(b.get(*at..*at + n)?).into_owned();
    *at += n;
    Some(s)
}

async fn serve_mqtt<S>(stream: S, s: Arc<Shared>) -> std::io::Result<()>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let (mut rd, mut wr) = tokio::io::split(stream);
    let (first, body) = mqtt::read_packet(&mut rd).await?;
    if first & 0xf0 != mqtt::CONNECT {
        return Ok(());
    }
    // Variable header: "MQTT", level, flags, keep-alive; then the payload.
    let mut at = 0;
    let _ = read_str(&body, &mut at);
    at += 4;
    let (_client, user, pass) = (read_str(&body, &mut at), read_str(&body, &mut at), read_str(&body, &mut at));
    let (want_user, want_pass) = crypto::mqtt_login(RRIOT.0, RRIOT.1, RRIOT.3);
    let revoked = s.revoked.load(std::sync::atomic::Ordering::SeqCst);
    if revoked || user.as_deref() != Some(want_user.as_str()) || pass.as_deref() != Some(want_pass.as_str()) {
        s.stats.lock().expect("poisoned").mqtt_refused += 1;
        wr.write_all(&mqtt::packet(mqtt::CONNACK, &[0, 5])).await?;
        return Ok(());
    }
    s.stats.lock().expect("poisoned").mqtt_connections += 1;
    wr.write_all(&mqtt::packet(mqtt::CONNACK, &[0, 0])).await?;
    let mut subscribed: Vec<String> = Vec::new();
    let mut next_id = 1u16;
    let mut kicked = s.kick.subscribe();
    loop {
        let (first, body) = tokio::select! {
            p = mqtt::read_packet(&mut rd) => p?,
            // A revoked sign-in drops the connection.
            _ = kicked.changed() => return Ok(()),
        };
        match first & 0xf0 {
            mqtt::SUBSCRIBE => {
                let mut at = 2;
                if let Some(topic) = read_str(&body, &mut at) {
                    subscribed.push(topic);
                }
                let mut ack = body[..2].to_vec();
                ack.push(1);
                wr.write_all(&mqtt::packet(mqtt::SUBACK, &ack)).await?;
            }
            mqtt::PUBLISH => {
                let Some((topic, id, payload)) = mqtt::read_publish(first, &body) else {
                    continue;
                };
                if let Some(id) = id {
                    wr.write_all(&mqtt::packet(mqtt::PUBACK, &id.to_be_bytes())).await?;
                }
                let Some((reply_topic, reply)) = vacuum(&s, &topic, &payload) else {
                    continue;
                };
                if subscribed.contains(&reply_topic) {
                    next_id = next_id.wrapping_add(1).max(1);
                    wr.write_all(&mqtt::publish(next_id, &reply_topic, &reply)).await?;
                }
            }
            mqtt::PINGREQ => wr.write_all(&mqtt::packet(mqtt::PINGRESP, &[])).await?,
            mqtt::DISCONNECT => return Ok(()),
            _ => {}
        }
    }
}

fn b64(v: &Value) -> String {
    base64::engine::general_purpose::STANDARD.encode(v.to_string())
}

fn unb64(s: &str) -> Option<Value> {
    serde_json::from_slice(&base64::engine::general_purpose::STANDARD.decode(s).ok()?).ok()
}

/// A vacuum's answer to a command published on `topic`: the topic it goes
/// back on and the sealed message.
fn vacuum(s: &Arc<Shared>, topic: &str, payload: &Bytes) -> Option<(String, Vec<u8>)> {
    let duid = topic.rsplit('/').next()?.to_string();
    let v = s.opts.vacuums.iter().find(|v| v.duid == duid)?.clone();
    let (crypto::REQUEST, body) = crypto::open(payload, &v.local_key)? else {
        return None;
    };
    let outer: Value = serde_json::from_slice(&body).ok()?;
    let req: Value = serde_json::from_str(outer["dps"]["101"].as_str()?).ok()?;
    let id = req["id"].as_u64()?;
    let method = req["method"].as_str()?.to_string();
    let params = req["params"].clone();
    s.stats.lock().expect("poisoned").methods.push((duid.clone(), method.clone()));
    let result: Result<Value, (i64, &str)> = if !v.camera {
        Err((-32601, "method not found"))
    } else {
        command(s, &v, &method, &params)
    };
    let inner = match result {
        Ok(r) => json!({ "id": id, "result": r }),
        Err((code, message)) => json!({ "id": id, "error": { "code": code, "message": message } }),
    };
    let t = u32::try_from(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_secs()).ok()?;
    let reply = json!({ "t": t, "dps": { "102": inner.to_string() } }).to_string();
    let reply_topic = topic.replacen("rr/m/i/", "rr/m/o/", 1);
    Some((reply_topic, crypto::seal(reply.as_bytes(), &v.local_key, t, 7, t, crypto::ANSWER)))
}

fn command(s: &Arc<Shared>, v: &FakeVacuum, method: &str, params: &Value) -> Result<Value, (i64, &'static str)> {
    let pattern_ok = |p: &Value| {
        v.pattern
            .as_deref()
            .is_none_or(|digits| p.as_str() == Some(crypto::pattern(digits).as_str()))
    };
    let mut cams = s.cameras.lock().expect("poisoned");
    let cam = cams.entry(v.duid.clone()).or_default();
    match method {
        "get_homesec_connect_status" => Ok(json!({ "status": 0, "client_id": cam.client.clone().unwrap_or_else(|| "none".into()) })),
        "check_homesec_password" => {
            if pattern_ok(&params["password"]) {
                Ok(json!(["ok"]))
            } else {
                Err((-1, "password error"))
            }
        }
        "start_camera_preview" => {
            if !pattern_ok(&params["password"]) {
                return Err((-1, "password error"));
            }
            cam.client = params["client_id"].as_str().map(str::to_string);
            cam.answer = None;
            cam.ice.clear();
            cam.sdp_polls = 0;
            s.stats.lock().expect("poisoned").previews += 1;
            Ok(json!(["ok"]))
        }
        "stop_camera_preview" => {
            cam.client = None;
            cam.answer = None;
            cam.to_sender = None;
            if let Some(stop) = cam.stop.take() {
                let _ = stop.send(());
            }
            s.stats.lock().expect("poisoned").stops += 1;
            Ok(json!(["ok"]))
        }
        "send_sdp_to_robot" => {
            let offer = params["app_sdp"]
                .as_str()
                .and_then(unb64)
                .and_then(|j| j["sdp"].as_str().map(str::to_string));
            let Some(offer) = offer else { return Err((-1, "bad sdp")) };
            let (from_tx, from_rx) = mpsc::channel(32);
            let (to_tx, mut to_rx) = mpsc::channel(32);
            let (stop_tx, stop_rx) = oneshot::channel();
            let counter = Arc::new(Count(Arc::clone(s)));
            tokio::spawn(async move {
                let _ = sender::sender(Side::Answerer, from_rx, to_tx, stop_rx, Duration::from_secs(30 * 60), None, counter).await;
            });
            let _ = from_tx.try_send(FromClient::Offer(offer));
            cam.to_sender = Some(from_tx);
            cam.stop = Some(stop_tx);
            let (duid, shared) = (v.duid.clone(), Arc::clone(s));
            tokio::spawn(async move {
                while let Some(m) = to_rx.recv().await {
                    let mut cams = shared.cameras.lock().expect("poisoned");
                    let cam = cams.entry(duid.clone()).or_default();
                    match m {
                        ToClient::Answer(a) => cam.answer = Some(b64(&json!({ "type": "answer", "sdp": a }))),
                        ToClient::Candidate(c) => cam.ice.push(b64(&json!({ "candidate": c, "sdpMLineIndex": 0, "sdpMid": "0" }))),
                        ToClient::Offer(_) => {}
                    }
                }
            });
            Ok(json!(["ok"]))
        }
        "get_device_sdp" => {
            cam.sdp_polls += 1;
            match (&cam.answer, cam.sdp_polls) {
                // The first poll is early, as a vacuum's often is.
                (Some(a), n) if n > 1 => Ok(json!({ "dev_sdp": a })),
                _ => Ok(json!({ "dev_sdp": "retry" })),
            }
        }
        "send_ice_to_robot" => {
            let c = params["app_ice"]
                .as_str()
                .and_then(unb64)
                .and_then(|j| j["candidate"].as_str().map(str::to_string));
            if let Some(c) = c {
                s.stats.lock().expect("poisoned").hub_candidates.push(c.clone());
                if let Some(tx) = &cam.to_sender {
                    let _ = tx.try_send(FromClient::Candidate(c));
                }
            }
            Ok(json!(["ok"]))
        }
        "get_device_ice" => {
            if cam.ice.is_empty() {
                Ok(json!({ "dev_ice": "retry" }))
            } else {
                Ok(json!({ "dev_ice": cam.ice }))
            }
        }
        "start_voice_chat" | "switch_video_quality" => Ok(json!(["ok"])),
        _ => Err((-32601, "method not found")),
    }
}
