//! Automations (ADR 0038) and time lapse (ADR 0039) end to end, with fakes
//! only: fake cameras that record what they're told (never a real siren),
//! a webhook receiver, a UnifiedPush distributor, an SMTP sink and an MQTT
//! broker in this process, and a fake clock.

use std::collections::{BTreeSet, HashMap};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use base64::Engine;
use camstead_core::api::*;
use camstead_core::clock::{Clock, FakeClock};
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, DriverInfo, StreamSource};
use camstead_hub::net::Interfaces;
use camstead_hub::state::AppState;
use camstead_hub::{HubOptions, api};
use chrono::{DateTime, Utc};
use futures::StreamExt;
use futures::stream::BoxStream;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::broadcast;
use tower::ServiceExt;

const JPEG: &[u8] = &[0xff, 0xd8, 0xff, 0xe0, 0, 0x10, b'J', b'F', b'I', b'F', 0xff, 0xd9];
const PORCH: &str = "192.168.1.50";
const GARAGE: &str = "192.168.1.60";
const BATTERY: &str = "192.168.1.70";

type Shared<T> = Arc<Mutex<T>>;

fn at(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
}

/// What the fake cameras were told, in order ("porch light on 80", …).
type Calls = Shared<Vec<String>>;

struct FakeCamera {
    host: String,
    name: &'static str,
    events: broadcast::Sender<DriverEvent>,
    calls: Calls,
    /// The camera's own rules (ADR 0042; the porch has two).
    rules: Shared<Vec<camstead_core::camera_rules::CameraRule>>,
}

impl FakeCamera {
    fn call(&self, what: String) {
        self.calls.lock().unwrap().push(format!("{} {what}", self.name));
    }
}

#[async_trait]
impl CameraDriver for FakeCamera {
    fn host(&self) -> &str {
        &self.host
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
    async fn ptz(&self, req: &PtzRequest) -> Result<(), DriverError> {
        if let PtzRequest::Preset { preset } = req {
            self.call(format!("preset {preset}"));
        }
        Ok(())
    }
    async fn siren(&self, on: bool, duration: Option<u32>) -> Result<(), DriverError> {
        // A fake: nothing sounds.
        self.call(format!("siren {on} {}", duration.unwrap_or(0)));
        Ok(())
    }
    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        let rx = self.events.subscribe();
        Ok(futures::stream::unfold(rx, |mut rx| async move { rx.recv().await.ok().map(|e| (e, rx)) }).boxed())
    }
    async fn privacy(&self) -> Result<bool, DriverError> {
        Ok(false)
    }
    async fn set_privacy(&self, on: bool) -> Result<bool, DriverError> {
        self.call(format!("privacy {}", if on { "on" } else { "off" }));
        Ok(on)
    }
    async fn light(&self) -> Result<LightState, DriverError> {
        Ok(LightState {
            on: false,
            brightness: Some(50),
        })
    }
    async fn set_light(&self, req: &LightRequest) -> Result<LightState, DriverError> {
        match (req.on, req.brightness) {
            (true, Some(b)) => self.call(format!("light on {b}")),
            (true, None) => self.call("light on".into()),
            (false, _) => self.call("light off".into()),
        }
        Ok(LightState {
            on: req.on,
            brightness: req.brightness,
        })
    }
    async fn camera_rules(&self) -> Result<camstead_core::camera_rules::CameraRules, DriverError> {
        Ok(camstead_core::camera_rules::CameraRules {
            rules: self.rules.lock().unwrap().clone(),
        })
    }
    async fn set_camera_rule(&self, id: u32, enabled: bool) -> Result<camstead_core::camera_rules::CameraRules, DriverError> {
        self.call(format!("rule {id} {}", if enabled { "on" } else { "off" }));
        for r in self.rules.lock().unwrap().iter_mut().filter(|r| r.id == id) {
            r.enabled = enabled;
        }
        self.camera_rules().await
    }
    async fn close(&self) {}
}

struct FakeFactory {
    events: HashMap<String, broadcast::Sender<DriverEvent>>,
    calls: Calls,
    rules: Shared<Vec<camstead_core::camera_rules::CameraRule>>,
}

fn name_of(host: &str) -> &'static str {
    match host {
        PORCH => "porch",
        GARAGE => "garage",
        _ => "battery",
    }
}

#[async_trait]
impl DriverFactory for FakeFactory {
    fn brand(&self) -> &'static str {
        "fake"
    }
    async fn connect(&self, req: &ConnectRequest) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
        let porch = req.host == PORCH;
        let info = DriverInfo {
            name: match name_of(&req.host) {
                "porch" => "Porch".into(),
                "garage" => "Garage".into(),
                _ => "Shed".into(),
            },
            model: Some("Fake 2".into()),
            firmware: None,
            serial: None,
            capabilities: Capabilities {
                snapshot: true,
                detections: vec![Detection::Motion, Detection::Person, Detection::Visitor],
                siren: porch,
                light: porch,
                privacy: true,
                battery: req.host == BATTERY,
                ptz: porch.then_some(PtzCaps {
                    pan: true,
                    tilt: true,
                    zoom: false,
                    presets: true,
                    guard: false,
                    patrol: false,
                    tracking: false,
                    calibrate: false,
                }),
                camera_rules: porch,
                ..Capabilities::default()
            },
            streams: vec![
                StreamInfo {
                    id: StreamId::Sub,
                    codec: "h264".into(),
                    width: 640,
                    height: 360,
                    fps: 10,
                    bitrate_kbps: 512,
                },
                StreamInfo {
                    id: StreamId::Main,
                    codec: "h264".into(),
                    width: 1920,
                    height: 1080,
                    fps: 20,
                    bitrate_kbps: 2048,
                },
            ],
            channel: None,
            extra: json!({}),
            factory_login: false,
        };
        Ok((self.restore(&req.host, "", "", &json!({}))?, info))
    }
    fn restore(&self, host: &str, _u: &str, _p: &str, _x: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        Ok(Arc::new(FakeCamera {
            host: host.into(),
            name: name_of(host),
            events: self.events[host].clone(),
            calls: Arc::clone(&self.calls),
            rules: Arc::clone(&self.rules),
        }))
    }
}

struct Harness {
    state: AppState,
    app: Router,
    events: HashMap<String, broadcast::Sender<DriverEvent>>,
    calls: Calls,
    clock: Arc<FakeClock>,
    dir: std::path::PathBuf,
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Saturday 2026-10-17, 23:00 UTC: night.
async fn harness() -> Harness {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let dir = std::env::temp_dir().join(format!("camstead-automations-test-{}", camstead_core::ids::new_id()));
    let events: HashMap<String, broadcast::Sender<DriverEvent>> = [PORCH, GARAGE, BATTERY]
        .into_iter()
        .map(|h| (h.to_string(), broadcast::channel(16).0))
        .collect();
    let calls: Calls = Arc::default();
    let clock = Arc::new(FakeClock::new(at("2026-10-17T23:00:00Z")));
    let opts = HubOptions {
        data_dir: dir.clone(),
        interfaces: Interfaces {
            lan: vec![IpAddr::V4(Ipv4Addr::LOCALHOST)],
            ..Default::default()
        },
        watch_network: false,
        watch_disk: false,
        advertise: Vec::new(),
        api_port: 8443,
        udp_port: 0,
        clock: Arc::clone(&clock) as Arc<dyn Clock>,
        factories: vec![Arc::new(FakeFactory {
            events: events.clone(),
            calls: Arc::clone(&calls),
            rules: Arc::new(Mutex::new(vec![
                camstead_core::camera_rules::CameraRule {
                    id: 0,
                    name: "Night alarm".into(),
                    enabled: true,
                },
                camstead_core::camera_rules::CameraRule {
                    id: 3,
                    name: "Porch light".into(),
                    enabled: false,
                },
            ])),
        })],
        notifier: Arc::new(|_: &Camera, _: &Event| {}) as camstead_hub::cameras::Notifier,
        cloud_url: None,
        no_cloud: false,
        this_phone: false,
        hosted_cloud_url: camstead_hub::cloud::CAMSTEAD_CLOUD_URL.into(),
        stun_servers: Vec::new(),
        turn: None,
        relay_status_ttl: camstead_hub::relay::DEFAULT_STATUS_TTL,
        random: Arc::new(camstead_core::random::FakeRandom::new(7)),
        secrets_key: None,
        home_networks: Vec::new(),
        can_restart: false,
    };
    let state = camstead_hub::start(opts).await.unwrap();
    // These tests were written for a hub that starts in Home; a new hub
    // starts in Away (ADR 0023, amendment 2026-12-04). Set like any change,
    // so the automations know it too.
    state.set_mode(ModeKind::Home, None).unwrap();
    let app = api::router(state.clone());
    Harness {
        state,
        app,
        events,
        calls,
        clock,
        dir,
    }
}

impl Harness {
    async fn call(&self, method: Method, path: &str, token: Option<&str>, body: Option<Value>) -> (StatusCode, Value, String) {
        let mut req = Request::builder().method(method).uri(path);
        if let Some(t) = token {
            req = req.header("authorization", format!("Bearer {t}"));
        }
        let req = match body {
            Some(b) => req
                .header("content-type", "application/json")
                .body(Body::from(b.to_string()))
                .unwrap(),
            None => req.body(Body::empty()).unwrap(),
        };
        let resp = self.app.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap().to_vec();
        let text = String::from_utf8_lossy(&bytes).to_string();
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null), text)
    }

    async fn pair_code(&self, code: &str, name: &str) -> String {
        let (status, body, _) = self
            .call(
                Method::POST,
                "/v1/pair",
                None,
                Some(json!({ "code": code, "deviceName": name, "platform": "android" })),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body["token"].as_str().unwrap().into()
    }

    async fn owner(&self) -> String {
        let link = api::next_pairing_code(&self.state).unwrap().uri;
        self.pair_code(&code_of(&link), "Owner").await
    }

    async fn invite(&self, by: &str, role: &str) -> String {
        let (status, link, _) = self
            .call(Method::POST, "/v1/invites", Some(by), Some(json!({ "role": role })))
            .await;
        assert_eq!(status, StatusCode::OK, "{link}");
        self.pair_code(&code_of(link["uri"].as_str().unwrap()), role).await
    }

    async fn add_camera(&self, token: &str, host: &str) -> String {
        let (status, cam, _) = self
            .call(
                Method::POST,
                "/v1/cameras",
                Some(token),
                Some(json!({ "host": host, "username": "admin", "password": "pw" })),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{cam}");
        let id: String = cam["id"].as_str().unwrap().into();
        let tx = self.events[host].clone();
        eventually("the camera's events", || tx.receiver_count() > 0).await;
        id
    }

    /// The camera sees `kinds` now (an empty set ends them).
    fn detect(&self, host: &str, kinds: &[Detection]) {
        let _ = self.events[host].send(DriverEvent::Detections(kinds.iter().copied().collect::<BTreeSet<_>>()));
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    async fn create(&self, token: &str, rule: Value) -> String {
        let (status, body, _) = self.call(Method::POST, "/v1/automations", Some(token), Some(rule)).await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        body["id"].as_str().unwrap().into()
    }

    async fn rule(&self, token: &str, id: &str) -> Value {
        let (status, body, _) = self.call(Method::GET, &format!("/v1/automations/{id}"), Some(token), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }

    /// The rule's next run after `before` (its `lastRun.at`).
    async fn ran(&self, token: &str, id: &str, before: Option<&str>) -> Value {
        for _ in 0..400 {
            let r = self.rule(token, id).await;
            let last = &r["lastRun"];
            if !last.is_null() && last["at"].as_str() != before {
                return last.clone();
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("the automation never ran");
    }
}

fn code_of(uri: &str) -> String {
    uri.split("&c=").nth(1).unwrap().split('&').next().unwrap().to_string()
}

async fn eventually<F: Fn() -> bool>(what: &str, f: F) {
    for _ in 0..400 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("timed out waiting for {what}");
}

/// What a test server received: headers and body.
type Posts = Shared<Vec<(axum::http::HeaderMap, Vec<u8>)>>;

/// A server that answers every POST to `/hook` with `status`.
async fn receiver(status: StatusCode) -> (String, Posts) {
    let seen: Posts = Arc::default();
    let s = Arc::clone(&seen);
    let app = Router::new().route(
        "/hook",
        axum::routing::post(move |headers: axum::http::HeaderMap, body: axum::body::Bytes| {
            let s = Arc::clone(&s);
            async move {
                s.lock().unwrap().push((headers, body.to_vec()));
                status
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}/hook"), seen)
}

/// The phone's push registration with a UnifiedPush distributor at `endpoint`.
fn unifiedpush(endpoint: &str) -> Value {
    use aws_lc_rs::agreement::{ECDH_P256, PrivateKey, X25519};
    use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
    let device_key = PrivateKey::generate(&X25519).unwrap();
    let web_key = PrivateKey::generate(&ECDH_P256).unwrap();
    json!({
        "provider": "unifiedpush",
        "token": endpoint,
        "publicKey": B64.encode(device_key.compute_public_key().unwrap().as_ref()),
        "webPush": { "p256dh": B64.encode(web_key.compute_public_key().unwrap().as_ref()), "auth": B64.encode([7u8; 16]) },
    })
}

/// A small SMTP server keeping every message.
async fn smtp_sink() -> (u16, Shared<Vec<String>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let mails: Shared<Vec<String>> = Arc::default();
    let mb = Arc::clone(&mails);
    tokio::spawn(async move {
        loop {
            let Ok((sock, _)) = listener.accept().await else { return };
            let mb = Arc::clone(&mb);
            tokio::spawn(async move {
                let (read, mut write) = sock.into_split();
                let mut lines = BufReader::new(read).lines();
                let _ = write.write_all(b"220 sink ESMTP\r\n").await;
                while let Ok(Some(line)) = lines.next_line().await {
                    let verb = line.split(' ').next().unwrap_or("").to_ascii_uppercase();
                    let reply: &[u8] = match verb.as_str() {
                        "EHLO" => b"250-sink\r\n250 AUTH PLAIN LOGIN\r\n",
                        "AUTH" => b"235 ok\r\n",
                        "DATA" => {
                            let _ = write.write_all(b"354 go\r\n").await;
                            let mut data = String::new();
                            while let Ok(Some(l)) = lines.next_line().await {
                                if l == "." {
                                    break;
                                }
                                data.push_str(&l);
                                data.push('\n');
                            }
                            mb.lock().unwrap().push(data);
                            b"250 kept\r\n"
                        }
                        "QUIT" => {
                            let _ = write.write_all(b"221 bye\r\n").await;
                            return;
                        }
                        _ => b"250 ok\r\n",
                    };
                    let _ = write.write_all(reply).await;
                }
            });
        }
    });
    (port, mails)
}

fn every_night() -> Value {
    json!({ "days": ["mon", "tue", "wed", "thu", "fri", "sat", "sun"], "start": "22:00", "end": "06:00", "timeZone": "UTC" })
}

fn outcomes(run: &Value) -> Vec<(String, String)> {
    run["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                r["action"].as_str().unwrap().to_string(),
                format!(
                    "{}{}",
                    r["outcome"].as_str().unwrap(),
                    r["reason"].as_str().map(|x| format!(":{x}")).unwrap_or_default()
                ),
            )
        })
        .collect()
}

// ---------------------------------------------------------------- a run

#[tokio::test]
async fn a_person_at_night_runs_every_step_against_the_fakes() {
    let h = harness().await;
    let owner = h.owner().await;
    let porch = h.add_camera(&owner, PORCH).await;
    let garage = h.add_camera(&owner, GARAGE).await;
    // The phone's push goes to a distributor here; the hub's mail to a sink
    // (its alert mail off: the rule says when).
    let (endpoint, pushes) = receiver(StatusCode::CREATED).await;
    let (status, _, _) = h
        .call(Method::PUT, "/v1/devices/current/push", Some(&owner), Some(unifiedpush(&endpoint)))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    // Off by default or by choice, people at the porch don't alert at Home by
    // themselves: the rule's alert does.
    let quiet_home = json!({ "cameras": { porch.as_str(): { "home": { "person": false } } } });
    let path = "/v1/devices/current/notifications";
    assert_eq!(h.call(Method::PUT, path, Some(&owner), Some(quiet_home)).await.0, StatusCode::OK);
    let (smtp, mails) = smtp_sink().await;
    let email = json!({ "enabled": false, "server": "127.0.0.1", "port": smtp, "security": "none", "username": "",
                        "from": "hub@example.com", "recipients": ["me@example.com"], "intervalSeconds": 300,
                        "picture": true, "cameras": [] });
    let (status, body, _) = h.call(Method::PUT, "/v1/hub/email", Some(&owner), Some(email)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (hook, hooks) = receiver(StatusCode::OK).await;
    let mut ws = h.state.ws.subscribe();

    let (_, list, _) = h.call(Method::GET, "/v1/automations", Some(&owner), None).await;
    assert_eq!(list, json!({ "automations": [], "mqtt": false, "email": true }));
    let id = h
        .create(
            &owner,
            json!({
                "name": "Person at night",
                "trigger": { "kind": "detection", "detections": ["person"], "cameras": [porch] },
                "conditions": { "hours": every_night() },
                "actions": [
                    { "action": "light", "camera": "trigger", "seconds": 5, "brightness": 80 },
                    { "action": "push" },
                    { "action": "email" },
                    { "action": "record", "camera": garage, "seconds": 10 },
                    { "action": "preset", "camera": "trigger", "preset": 3 },
                    { "action": "webhook", "url": hook, "header": "X-Secret", "secret": "hook-s3cret" },
                    { "action": "mqtt" },
                    { "action": "siren", "camera": "trigger", "seconds": 2 },
                    { "action": "preset", "camera": "trigger", "preset": 0, "delaySeconds": 1 }
                ]
            }),
        )
        .await;
    let (_, _, text) = h.call(Method::GET, "/v1/automations", Some(&owner), None).await;
    assert!(!text.contains("hook-s3cret") && text.contains("\"hasSecret\":true"), "{text}");

    // A person on the porch at night.
    h.detect(PORCH, &[Detection::Person]);
    let run = h.ran(&owner, &id, None).await;
    assert_eq!(run["cause"]["kind"], "detection");
    assert_eq!(
        (run["cause"]["cameraName"].as_str(), run["cause"]["detection"].as_str()),
        (Some("Porch"), Some("person"))
    );
    let expected: Vec<(String, String)> = [
        ("light", "ok"),
        ("push", "ok"),
        ("email", "ok"),
        ("record", "ok"),
        ("preset", "ok"),
        ("webhook", "ok"),
        ("mqtt", "skipped:mqtt_off"),
        ("siren", "ok"),
        ("preset", "ok"),
    ]
    .iter()
    .map(|(a, o)| (a.to_string(), o.to_string()))
    .collect();
    assert_eq!(outcomes(&run), expected);
    assert_eq!(run["ok"], true);
    assert_eq!(
        h.calls(),
        vec!["porch light on 80", "porch preset 3", "porch siren true 2", "porch preset 0"]
    );

    // The webhook got the run, with its secret, from the hub.
    let (headers, body) = hooks.lock().unwrap()[0].clone();
    assert_eq!(headers["x-secret"], "hook-s3cret");
    assert_eq!(headers["content-type"], "application/json");
    assert!(headers["user-agent"].to_str().unwrap().starts_with("Camstead-Hub/"));
    let payload: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(payload["v"], 1);
    assert_eq!(payload["automation"], json!({ "id": id, "name": "Person at night" }));
    assert_eq!(payload["cause"]["cameraId"], json!(porch));
    assert_eq!(payload["hubId"], json!(h.state.identity.hub_id));
    // The push reached the phone's distributor; the mail the sink.
    assert_eq!(pushes.lock().unwrap().len(), 1);
    eventually("the mail", || !mails.lock().unwrap().is_empty()).await;
    assert!(mails.lock().unwrap()[0].contains("Person at night: Porch saw someone"));
    // The clip on the garage camera is the rule's.
    let mut titled = false;
    while let Ok(m) = ws.try_recv() {
        if let WsMessage::Clip { clip } = m
            && clip.camera_id == garage
            && clip.title.as_deref() == Some("Person at night")
        {
            titled = true;
        }
    }
    assert!(titled, "a clip on the garage, titled with the rule");

    // The light goes off after its 5 s; the rule is held meanwhile.
    h.detect(PORCH, &[]);
    h.detect(PORCH, &[Detection::Person]);
    eventually("the light off", || h.calls().contains(&"porch light off".to_string())).await;
    let again = h.rule(&owner, &id).await;
    assert_eq!(again["lastRun"]["at"], run["at"], "held while it ran");
    assert_eq!(h.calls().iter().filter(|c| c.contains("light on")).count(), 1);

    // The activity log: the run, and what it did, as the automation.
    let (_, audit, _) = h.call(Method::GET, "/v1/audit", Some(&owner), None).await;
    let entries = audit["entries"].as_array().unwrap();
    let ran = entries.iter().find(|e| e["action"] == "automationRan").unwrap();
    assert_eq!(
        (ran["actor"].as_str(), ran["detail"].as_str(), ran["subject"].as_str()),
        (Some("Automation"), Some("ok"), Some("Person at night"))
    );
    let light = entries.iter().find(|e| e["action"] == "light").unwrap();
    assert_eq!(light["actor"], "Automation: Person at night");
    assert!(
        entries
            .iter()
            .any(|e| e["action"] == "siren" && e["actor"] == "Automation: Person at night")
    );
    assert!(
        entries
            .iter()
            .any(|e| e["action"] == "automationChanged" && e["detail"] == "created")
    );
}

#[tokio::test]
async fn conditions_and_cooldowns_hold_rules_back() {
    let h = harness().await;
    let owner = h.owner().await;
    let porch = h.add_camera(&owner, PORCH).await;
    let (hook, hooks) = receiver(StatusCode::OK).await;
    let webhook = json!({ "action": "webhook", "url": hook });
    // Daytime only: not at 23:00.
    let day = h
        .create(
            &owner,
            json!({ "name": "Daytime", "trigger": { "kind": "detection", "detections": ["person"], "cameras": [] },
                    "conditions": { "hours": { "days": ["sat"], "start": "08:00", "end": "18:00", "timeZone": "UTC" } },
                    "actions": [webhook] }),
        )
        .await;
    // Away only, with a short cooldown.
    let away = h
        .create(
            &owner,
            json!({ "name": "Away", "trigger": { "kind": "detection", "detections": ["person", "visitor"], "cameras": [porch] },
                    "conditions": { "mode": "away" }, "cooldownSeconds": 10, "actions": [webhook] }),
        )
        .await;
    h.detect(PORCH, &[Detection::Person]);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(h.rule(&owner, &day).await["lastRun"].is_null(), "outside its hours");
    assert!(h.rule(&owner, &away).await["lastRun"].is_null(), "the hub is at home");
    assert!(hooks.lock().unwrap().is_empty());

    // Away: the next person sets it off.
    h.detect(PORCH, &[]);
    let (status, _, _) = h.call(Method::PUT, "/v1/mode", Some(&owner), Some(json!({ "mode": "away" }))).await;
    assert_eq!(status, StatusCode::OK);
    h.detect(PORCH, &[Detection::Person]);
    let first = h.ran(&owner, &away, None).await;
    assert_eq!(outcomes(&first), vec![("webhook".to_string(), "ok".to_string())]);
    // Within its cooldown: a doorbell press doesn't.
    h.detect(PORCH, &[]);
    h.detect(PORCH, &[Detection::Visitor]);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(h.rule(&owner, &away).await["lastRun"]["at"], first["at"]);
    assert_eq!(hooks.lock().unwrap().len(), 1);
    // After it, the next press does.
    h.clock.advance(chrono::Duration::seconds(11));
    h.detect(PORCH, &[]);
    h.detect(PORCH, &[Detection::Visitor]);
    let second = h.ran(&owner, &away, first["at"].as_str()).await;
    assert_eq!(second["cause"]["detection"], "visitor");
    assert_eq!(hooks.lock().unwrap().len(), 2);
    // Switched off: nothing.
    let (status, off, _) = h
        .call(
            Method::PATCH,
            &format!("/v1/automations/{away}"),
            Some(&owner),
            Some(json!({ "enabled": false })),
        )
        .await;
    assert_eq!((status, off["enabled"].as_bool()), (StatusCode::OK, Some(false)));
    h.clock.advance(chrono::Duration::seconds(11));
    h.detect(PORCH, &[]);
    h.detect(PORCH, &[Detection::Person]);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(hooks.lock().unwrap().len(), 2);
    assert!(h.rule(&owner, &day).await["lastRun"].is_null());
}

#[tokio::test]
async fn mode_changes_set_rules_off_without_looping() {
    let h = harness().await;
    let owner = h.owner().await;
    h.add_camera(&owner, PORCH).await;
    h.add_camera(&owner, GARAGE).await;
    // Everyone left → privacy off everywhere, and (by mistake) back home;
    // back home → away again. Each can run once a minute: no loop.
    let left = h
        .create(
            &owner,
            json!({ "name": "Everyone left", "trigger": { "kind": "mode", "mode": "away" },
                    "actions": [ { "action": "privacy", "camera": "all", "on": false }, { "action": "mode", "mode": "home" } ] }),
        )
        .await;
    let home = h
        .create(
            &owner,
            json!({ "name": "Someone home", "trigger": { "kind": "mode", "mode": "home" },
                    "actions": [ { "action": "mode", "mode": "away" } ] }),
        )
        .await;
    let (status, _, _) = h.call(Method::PUT, "/v1/mode", Some(&owner), Some(json!({ "mode": "away" }))).await;
    assert_eq!(status, StatusCode::OK);
    let l = h.ran(&owner, &left, None).await;
    assert_eq!(l["cause"], json!({ "kind": "mode", "mode": "away", "changedBy": "Owner" }));
    assert_eq!(outcomes(&l), vec![("privacy".into(), "ok".into()), ("mode".into(), "ok".into())]);
    let o = h.ran(&owner, &home, None).await;
    assert_eq!(o["cause"]["changedBy"], "Automation: Everyone left");
    tokio::time::sleep(Duration::from_millis(500)).await;
    // "Everyone left" was within its cooldown when its own chain came back.
    assert_eq!(h.rule(&owner, &left).await["lastRun"]["at"], l["at"]);
    let (_, mode, _) = h.call(Method::GET, "/v1/mode", Some(&owner), None).await;
    assert_eq!(
        (mode["mode"].as_str(), mode["changedBy"].as_str()),
        (Some("away"), Some("Automation: Someone home"))
    );
    let privacy: Vec<String> = h.calls().into_iter().filter(|c| c.contains("privacy")).collect();
    assert_eq!(privacy, vec!["porch privacy off", "garage privacy off"], "once each");
    // The same mode again isn't a change.
    h.clock.advance(chrono::Duration::seconds(120));
    let (status, _, _) = h.call(Method::PUT, "/v1/mode", Some(&owner), Some(json!({ "mode": "away" }))).await;
    assert_eq!(status, StatusCode::OK);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(h.rule(&owner, &left).await["lastRun"]["at"], l["at"]);
}

// ---------------------------------------------------------------- v2 (2026-10-17, ADR 0042)

/// Long enough for a detection to reach the rules (real time; the hub's
/// clock is the fake one).
async fn settle() {
    tokio::time::sleep(Duration::from_millis(300)).await;
}

impl Harness {
    /// A person seen on `host` and gone again, at the hub's clock now.
    async fn person(&self, host: &str) {
        self.detect(host, &[Detection::Person]);
        settle().await;
        self.detect(host, &[]);
        settle().await;
    }

    async fn last_at(&self, token: &str, id: &str) -> Value {
        self.rule(token, id).await["lastRun"]["at"].clone()
    }
}

fn person_on(camera: &str) -> Value {
    json!({ "kind": "detection", "detections": ["person"], "cameras": [camera] })
}

#[tokio::test]
async fn two_cameras_within_the_window_run_it_and_outside_it_dont() {
    let h = harness().await;
    let owner = h.owner().await;
    let porch = h.add_camera(&owner, PORCH).await;
    let garage = h.add_camera(&owner, GARAGE).await;
    let (hook, hooks) = receiver(StatusCode::OK).await;
    let id = h
        .create(
            &owner,
            json!({ "name": "Someone walks up",
                    "trigger": { "kind": "combined", "match": "all", "withinSeconds": 30, "inOrder": true,
                                 "triggers": [person_on(&porch), person_on(&garage)] },
                    "cooldownSeconds": 10, "actions": [ { "action": "webhook", "url": hook } ] }),
        )
        .await;
    // The porch alone does nothing; the garage 20 s later completes it.
    h.person(PORCH).await;
    assert!(h.rule(&owner, &id).await["lastRun"].is_null());
    h.clock.advance(chrono::Duration::seconds(20));
    h.detect(GARAGE, &[Detection::Person]);
    let run = h.ran(&owner, &id, None).await;
    assert_eq!(
        (run["cause"]["cameraId"].as_str(), run["cause"]["detection"].as_str()),
        (Some(garage.as_str()), Some("person")),
        "the one that completed it"
    );
    assert_eq!(hooks.lock().unwrap().len(), 1);
    h.detect(GARAGE, &[]);
    settle().await;
    let first = h.last_at(&owner, &id).await;

    // 31 s apart is outside the window: no run.
    h.clock.advance(chrono::Duration::seconds(60));
    h.person(PORCH).await;
    h.clock.advance(chrono::Duration::seconds(31));
    h.person(GARAGE).await;
    assert_eq!(h.last_at(&owner, &id).await, first);
    // The wrong way round: no run either.
    h.clock.advance(chrono::Duration::seconds(60));
    h.person(GARAGE).await;
    h.clock.advance(chrono::Duration::seconds(10));
    h.person(PORCH).await;
    assert_eq!(h.last_at(&owner, &id).await, first);
    assert_eq!(hooks.lock().unwrap().len(), 1);
    // That porch, then the garage 10 s later: it runs again.
    h.clock.advance(chrono::Duration::seconds(10));
    h.detect(GARAGE, &[Detection::Person]);
    let second = h.ran(&owner, &id, first.as_str()).await;
    assert_eq!(second["cause"]["cameraId"], garage.as_str());
    assert_eq!(hooks.lock().unwrap().len(), 2);
    h.detect(GARAGE, &[]);
    settle().await;
    // Completed again within the cooldown: held back, not run later.
    h.clock.advance(chrono::Duration::seconds(2));
    h.person(PORCH).await;
    h.clock.advance(chrono::Duration::seconds(2));
    h.person(GARAGE).await;
    assert_eq!(h.last_at(&owner, &id).await, second["at"]);
    h.clock.advance(chrono::Duration::seconds(60));
    h.person(GARAGE).await;
    assert_eq!(h.last_at(&owner, &id).await, second["at"], "the old porch doesn't count");
    assert_eq!(hooks.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn any_of_several_runs_on_each_one() {
    let h = harness().await;
    let owner = h.owner().await;
    let porch = h.add_camera(&owner, PORCH).await;
    let (hook, hooks) = receiver(StatusCode::OK).await;
    let id = h
        .create(
            &owner,
            json!({ "name": "Porch or away",
                    "trigger": { "kind": "combined", "match": "any",
                                 "triggers": [person_on(&porch), { "kind": "mode", "mode": "away" }] },
                    "cooldownSeconds": 10, "actions": [ { "action": "webhook", "url": hook } ] }),
        )
        .await;
    h.detect(PORCH, &[Detection::Person]);
    let first = h.ran(&owner, &id, None).await;
    assert_eq!(first["cause"]["kind"], "detection");
    h.clock.advance(chrono::Duration::seconds(11));
    let (status, _, _) = h.call(Method::PUT, "/v1/mode", Some(&owner), Some(json!({ "mode": "away" }))).await;
    assert_eq!(status, StatusCode::OK);
    let second = h.ran(&owner, &id, first["at"].as_str()).await;
    assert_eq!(second["cause"]["kind"], "mode");
    assert_eq!(hooks.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn conditions_on_another_cameras_state_hold_rules_back() {
    let h = harness().await;
    let owner = h.owner().await;
    let porch = h.add_camera(&owner, PORCH).await;
    let garage = h.add_camera(&owner, GARAGE).await;
    let (hook, hooks) = receiver(StatusCode::OK).await;
    let rule = |conditions: Value| {
        json!({ "name": "Porch, if the garage", "trigger": person_on(&porch),
                "conditions": { "cameras": conditions }, "cooldownSeconds": 10,
                "actions": [ { "action": "webhook", "url": hook } ] })
    };
    let id = h
        .create(
            &owner,
            rule(json!([ { "camera": garage, "state": "seen", "detections": ["person"], "withinSeconds": 60 } ])),
        )
        .await;
    // The garage saw nobody: the porch runs nothing.
    h.person(PORCH).await;
    assert!(h.rule(&owner, &id).await["lastRun"].is_null());
    // The garage saw someone 30 s ago: it runs.
    h.person(GARAGE).await;
    h.clock.advance(chrono::Duration::seconds(30));
    h.detect(PORCH, &[Detection::Person]);
    let first = h.ran(&owner, &id, None).await;
    h.detect(PORCH, &[]);
    settle().await;
    // 100 s later the garage's person is too old.
    h.clock.advance(chrono::Duration::seconds(100));
    h.person(PORCH).await;
    assert_eq!(h.last_at(&owner, &id).await, first["at"]);

    // Only while the garage is in privacy mode.
    let (status, _, _) = h
        .call(
            Method::PUT,
            &format!("/v1/automations/{id}"),
            Some(&owner),
            Some(rule(json!([ { "camera": garage, "state": "privacyOn" } ]))),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    h.clock.advance(chrono::Duration::seconds(20));
    h.person(PORCH).await;
    assert_eq!(h.last_at(&owner, &id).await, first["at"]);
    let (status, cam, _) = h
        .call(
            Method::PUT,
            &format!("/v1/cameras/{garage}/privacy"),
            Some(&owner),
            Some(json!({ "on": true })),
        )
        .await;
    assert_eq!((status, cam["status"].as_str()), (StatusCode::OK, Some("privacy")));
    h.clock.advance(chrono::Duration::seconds(20));
    h.detect(PORCH, &[Detection::Person]);
    let second = h.ran(&owner, &id, first["at"].as_str()).await;
    assert_eq!(second["cause"]["cameraId"], porch.as_str());
    assert_eq!(hooks.lock().unwrap().len(), 2);
    // A condition on a camera the hub doesn't have can't be saved.
    let (status, _, _) = h
        .call(
            Method::POST,
            "/v1/automations",
            Some(&owner),
            Some(rule(
                json!([ { "camera": "0192a8f0-0000-7000-8000-00000000dead", "state": "offline" } ]),
            )),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn removing_a_camera_switches_off_rules_that_wait_for_it_or_ask_about_it() {
    let h = harness().await;
    let owner = h.owner().await;
    let porch = h.add_camera(&owner, PORCH).await;
    let garage = h.add_camera(&owner, GARAGE).await;
    let walk = h
        .create(
            &owner,
            json!({ "name": "Walk", "trigger": { "kind": "combined", "match": "all", "withinSeconds": 30,
                    "triggers": [person_on(&porch), person_on(&garage)] }, "actions": [ { "action": "push" } ] }),
        )
        .await;
    let asks = h
        .create(
            &owner,
            json!({ "name": "Asks", "trigger": person_on(&porch),
                    "conditions": { "cameras": [ { "camera": garage, "state": "offline" } ] },
                    "actions": [ { "action": "push" } ] }),
        )
        .await;
    let (status, _, _) = h.call(Method::DELETE, &format!("/v1/cameras/{garage}"), Some(&owner), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let w = h.rule(&owner, &walk).await;
    assert_eq!(w["enabled"], false);
    assert_eq!(w["trigger"]["triggers"][1]["cameras"], json!([]));
    let a = h.rule(&owner, &asks).await;
    assert_eq!(a["enabled"], false);
    assert!(a.get("conditions").is_none(), "{a}");
}

#[tokio::test]
async fn the_cameras_own_rules_are_listed_and_switched_by_the_owner() {
    let h = harness().await;
    let owner = h.owner().await;
    let porch = h.add_camera(&owner, PORCH).await;
    let garage = h.add_camera(&owner, GARAGE).await;
    let admin = h.invite(&owner, "admin").await;
    let member = h.invite(&owner, "member").await;
    let (_, cam, _) = h.call(Method::GET, &format!("/v1/cameras/{porch}"), Some(&owner), None).await;
    assert_eq!(cam["capabilities"]["cameraRules"], true);
    let path = format!("/v1/cameras/{porch}/camera-rules");
    let (status, rules, _) = h.call(Method::GET, &path, Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        rules,
        serde_json::from_str::<Value>(include_str!("../../../../contracts/fixtures/hub/camera_rules.json")).unwrap()
    );
    assert_eq!(h.call(Method::GET, &path, Some(&member), None).await.0, StatusCode::FORBIDDEN);
    let on = json!({ "enabled": true });
    assert_eq!(
        h.call(Method::PUT, &format!("{path}/3"), Some(&admin), Some(on.clone())).await.0,
        StatusCode::FORBIDDEN,
        "admins read"
    );
    let (status, after, _) = h.call(Method::PUT, &format!("{path}/3"), Some(&owner), Some(on.clone())).await;
    assert_eq!(status, StatusCode::OK, "{after}");
    assert_eq!(after["rules"][1], json!({ "id": 3, "name": "Porch light", "enabled": true }));
    assert_eq!(h.calls(), vec!["porch rule 3 on"]);
    let (status, err, _) = h.call(Method::PUT, &format!("{path}/9"), Some(&owner), Some(on.clone())).await;
    assert_eq!((status, err["error"]["code"].as_str()), (StatusCode::NOT_FOUND, Some("not_found")));
    let (status, err, _) = h
        .call(Method::GET, &format!("/v1/cameras/{garage}/camera-rules"), Some(&owner), None)
        .await;
    assert_eq!((status, err["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("unsupported")));
    let (_, audit, _) = h.call(Method::GET, "/v1/audit?limit=1", Some(&owner), None).await;
    assert_eq!(
        (audit["entries"][0]["action"].as_str(), audit["entries"][0]["detail"].as_str()),
        (Some("cameraSettings"), Some("cameraRules"))
    );
    // Back as it was.
    h.call(Method::PUT, &format!("{path}/3"), Some(&owner), Some(json!({ "enabled": false })))
        .await;
}

/// An automation's Alert at Home goes only to the phones that don't hear
/// the camera at Home already (`homeCameras`, ADR 0019 amendment
/// 2026-12-09): those got the event's own alert, and none gets it twice.
#[tokio::test]
async fn an_alert_step_at_home_skips_phones_that_hear_the_camera_there() {
    let h = harness().await;
    let owner = h.owner().await;
    let member = h.invite(&owner, "member").await;
    let porch = h.add_camera(&owner, PORCH).await;
    let (owner_up, owner_posts) = receiver(StatusCode::CREATED).await;
    let (member_up, member_posts) = receiver(StatusCode::CREATED).await;
    for (token, endpoint) in [(&owner, &owner_up), (&member, &member_up)] {
        let (status, _, _) = h
            .call(Method::PUT, "/v1/devices/current/push", Some(token), Some(unifiedpush(endpoint)))
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }
    let (status, _, _) = h
        .call(
            Method::PUT,
            "/v1/devices/current/notifications",
            Some(&owner),
            Some(json!({ "homeCameras": [porch] })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    // The member doesn't want people there at Home (a doorbell's default).
    let (status, _, _) = h
        .call(
            Method::PUT,
            "/v1/devices/current/notifications",
            Some(&member),
            Some(json!({ "cameras": { porch.as_str(): { "home": { "person": false } } } })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let id = h
        .create(
            &owner,
            json!({ "name": "Porch", "trigger": person_on(&porch), "actions": [ { "action": "push" } ] }),
        )
        .await;
    h.detect(PORCH, &[Detection::Person]);
    let run = h.ran(&owner, &id, None).await;
    assert_eq!(outcomes(&run), vec![("push".to_string(), "ok".to_string())]);
    assert_eq!(member_posts.lock().unwrap().len(), 1, "Away only: the rule's alert");
    assert!(owner_posts.lock().unwrap().is_empty(), "heard at Home: not a second one");
}

// ---------------------------------------------------------------- the API

#[tokio::test]
async fn the_api_checks_rules_keeps_secrets_and_tests_without_a_sound() {
    let h = harness().await;
    let owner = h.owner().await;
    let admin = h.invite(&owner, "admin").await;
    let member = h.invite(&owner, "member").await;
    let porch = h.add_camera(&owner, PORCH).await;
    let garage = h.add_camera(&owner, GARAGE).await;
    let (hook, hooks) = receiver(StatusCode::OK).await;
    let rule = |url: &str, secret: Option<&str>| {
        let mut webhook = json!({ "action": "webhook", "url": url, "header": "Authorization" });
        if let Some(s) = secret {
            webhook["secret"] = json!(s);
        }
        json!({ "name": "Doorbell", "trigger": { "kind": "detection", "detections": ["visitor"], "cameras": [porch] },
                "actions": [ webhook, { "action": "siren", "camera": "trigger", "seconds": 5 }, { "action": "push" }, { "action": "email" } ] })
    };

    // Owners and admins; members and viewers can't even read them.
    assert_eq!(
        h.call(Method::GET, "/v1/automations", Some(&member), None).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        h.call(Method::POST, "/v1/automations", Some(&member), Some(rule(&hook, None)))
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    let id = h.create(&admin, rule(&hook, Some("Bearer t0ken"))).await;

    // What can't be saved.
    let mut unknown = rule(&hook, None);
    unknown["trigger"]["cameras"] = json!(["0192a8f0-0000-7000-8000-00000000dead"]);
    let mut trigger_on_mode = rule(&hook, None);
    trigger_on_mode["trigger"] = json!({ "kind": "mode", "mode": "away" });
    let mut login = rule(&hook, None);
    login["actions"][0]["url"] = json!("http://me:pw@127.0.0.1/hook");
    for bad in [unknown, trigger_on_mode, login] {
        let (status, body, _) = h.call(Method::POST, "/v1/automations", Some(&owner), Some(bad)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    }

    // The test: no sound, the rest goes; a notice stands in for the alert.
    let (status, run, _) = h
        .call(Method::POST, &format!("/v1/automations/{id}/test"), Some(&owner), None)
        .await;
    assert_eq!(status, StatusCode::OK, "{run}");
    assert_eq!(run["cause"], json!({ "kind": "test" }));
    assert_eq!(
        outcomes(&run),
        vec![
            ("webhook".into(), "ok".into()),
            ("siren".into(), "skipped:test".into()),
            ("push".into(), "skipped:nobody".into()),
            ("email".into(), "skipped:not_set_up".into()),
        ]
    );
    assert!(!h.calls().iter().any(|c| c.contains("siren")), "never a sound from a test");
    assert_eq!(hooks.lock().unwrap()[0].0["authorization"], "Bearer t0ken");
    assert_eq!(h.rule(&owner, &id).await["lastRun"], run);

    // Left out: the secret stays for the same address; a new one gets none.
    let (status, kept, _) = h
        .call(Method::PUT, &format!("/v1/automations/{id}"), Some(&owner), Some(rule(&hook, None)))
        .await;
    assert_eq!((status, kept["actions"][0]["hasSecret"].as_bool()), (StatusCode::OK, Some(true)));
    let (other, other_hooks) = receiver(StatusCode::OK).await;
    let (_, moved, text) = h
        .call(
            Method::PUT,
            &format!("/v1/automations/{id}"),
            Some(&owner),
            Some(rule(&other, None)),
        )
        .await;
    assert_eq!(moved["actions"][0].get("hasSecret"), None, "{text}");
    h.call(Method::POST, &format!("/v1/automations/{id}/test"), Some(&owner), None)
        .await;
    assert!(other_hooks.lock().unwrap()[0].0.get("authorization").is_none());
    // A webhook that refuses fails the step.
    let (refusing, _) = receiver(StatusCode::INTERNAL_SERVER_ERROR).await;
    h.call(
        Method::PUT,
        &format!("/v1/automations/{id}"),
        Some(&owner),
        Some(rule(&refusing, None)),
    )
    .await;
    let (_, run, _) = h
        .call(Method::POST, &format!("/v1/automations/{id}/test"), Some(&owner), None)
        .await;
    assert_eq!((run["ok"].as_bool(), outcomes(&run)[0].1.as_str()), (Some(false), "failed:refused"));
    let (_, audit, _) = h.call(Method::GET, "/v1/audit", Some(&owner), None).await;
    assert!(
        audit["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["action"] == "automationRan" && e["detail"] == "test")
    );

    // A removed camera: a rule that named only it is switched off.
    let garage_rule = h
        .create(
            &owner,
            json!({ "name": "Garage", "trigger": { "kind": "detection", "detections": ["motion"], "cameras": [garage] },
                    "actions": [ { "action": "record", "camera": porch, "seconds": 10 } ] }),
        )
        .await;
    assert_eq!(
        h.call(Method::DELETE, &format!("/v1/cameras/{garage}"), Some(&owner), None).await.0,
        StatusCode::NO_CONTENT
    );
    let g = h.rule(&owner, &garage_rule).await;
    assert_eq!((g["enabled"].as_bool(), g["trigger"]["cameras"].clone()), (Some(false), json!([])));

    // Deleted.
    assert_eq!(
        h.call(Method::DELETE, &format!("/v1/automations/{id}"), Some(&admin), None).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        h.call(Method::GET, &format!("/v1/automations/{id}"), Some(&owner), None).await.0,
        StatusCode::NOT_FOUND
    );
}

// ---------------------------------------------------------------- MQTT

#[tokio::test]
async fn an_mqtt_step_publishes_the_run_not_retained() {
    use rumqttc::{AsyncClient, MqttOptions, QoS};
    let h = harness().await;
    let owner = h.owner().await;
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let server = rumqttd::ServerSettings {
        name: format!("v4-{port}"),
        listen: SocketAddr::from(([127, 0, 0, 1], port)),
        tls: None,
        next_connection_delay_ms: 1,
        connections: rumqttd::ConnectionSettings {
            connection_timeout_ms: 5000,
            max_payload_size: 1 << 20,
            max_inflight_count: 500,
            auth: None,
            external_auth: None,
            dynamic_filters: true,
        },
    };
    let config = rumqttd::Config {
        router: rumqttd::RouterConfig {
            max_connections: 10,
            max_outgoing_packet_count: 500,
            max_segment_size: 1 << 20,
            max_segment_count: 10,
            ..Default::default()
        },
        v4: Some(HashMap::from([("v4".to_string(), server)])),
        ..Default::default()
    };
    std::thread::spawn(move || {
        let _ = rumqttd::Broker::new(config).start();
    });
    eventually("the broker", || std::net::TcpStream::connect(("127.0.0.1", port)).is_ok()).await;

    // Home Assistant's side.
    let (client, mut events) = AsyncClient::new(MqttOptions::new("watcher", "127.0.0.1", port), 64);
    client.subscribe("camstead/automation/#", QoS::AtLeastOnce).await.unwrap();
    // Device triggers (ADR 0042).
    client
        .subscribe("homeassistant/device_automation/#", QoS::AtLeastOnce)
        .await
        .unwrap();
    let got: Shared<Vec<(String, Vec<u8>, bool)>> = Arc::default();
    let g = Arc::clone(&got);
    tokio::spawn(async move {
        loop {
            match events.poll().await {
                Ok(rumqttc::Event::Incoming(rumqttc::Packet::Publish(p))) => {
                    g.lock().unwrap().push((p.topic, p.payload.to_vec(), p.retain));
                }
                Ok(_) => {}
                Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
            }
        }
    });
    let mut config = camstead_mqtt::Config::parse(&format!("mqtt://127.0.0.1:{port}"), None, None).unwrap();
    config.retry_min = Duration::from_millis(100);
    let _bridge = camstead_hub::mqtt::spawn(&h.state, config).unwrap();
    let id = h
        .create(
            &owner,
            json!({ "name": "Everyone left", "trigger": { "kind": "mode", "mode": "away" }, "actions": [ { "action": "mqtt" } ] }),
        )
        .await;
    let (_, list, _) = h.call(Method::GET, "/v1/automations", Some(&owner), None).await;
    assert_eq!(list["mqtt"], true);
    // Give the bridge its connection, then leave.
    tokio::time::sleep(Duration::from_millis(500)).await;
    h.call(Method::PUT, "/v1/mode", Some(&owner), Some(json!({ "mode": "away" }))).await;
    let run = h.ran(&owner, &id, None).await;
    assert_eq!(outcomes(&run), vec![("mqtt".to_string(), "ok".to_string())]);
    let run_topic = format!("camstead/automation/{id}");
    let of = |topic: &str| -> Vec<(Vec<u8>, bool)> {
        got.lock()
            .unwrap()
            .iter()
            .filter(|(t, ..)| t == topic)
            .map(|(_, p, r)| (p.clone(), *r))
            .collect()
    };
    eventually("the automation's message", || !of(&run_topic).is_empty()).await;
    let (payload, retain) = of(&run_topic)[0].clone();
    assert!(!retain);
    let payload: Value = serde_json::from_slice(&payload).unwrap();
    assert_eq!(payload["cause"], json!({ "kind": "mode", "mode": "away", "changedBy": "Owner" }));
    assert_eq!(payload["automation"]["name"], "Everyone left");

    // The rule is a Home Assistant device trigger on the hub (ADR 0042):
    // renamed, its config follows; deleted, it's cleared.
    let config = format!(
        "homeassistant/device_automation/camstead_{}/automation_{id}/config",
        h.state.identity.hub_id
    );
    let subtype = |p: &[u8]| serde_json::from_slice::<Value>(p).ok().map(|v| v["subtype"].clone());
    eventually("the device trigger", || {
        of(&config).iter().any(|(p, _)| subtype(p) == Some(json!("Everyone left")))
    })
    .await;
    let cfg: Value = serde_json::from_slice(&of(&config)[0].0).unwrap();
    assert_eq!(
        (cfg["topic"].as_str(), cfg["type"].as_str()),
        (Some(run_topic.as_str()), Some("ran"))
    );
    let renamed = json!({ "name": "Nobody home", "trigger": { "kind": "mode", "mode": "away" }, "actions": [ { "action": "mqtt" } ] });
    let (status, _, _) = h
        .call(Method::PUT, &format!("/v1/automations/{id}"), Some(&owner), Some(renamed))
        .await;
    assert_eq!(status, StatusCode::OK);
    eventually("the renamed trigger", || {
        of(&config).iter().any(|(p, _)| subtype(p) == Some(json!("Nobody home")))
    })
    .await;
    let (status, _, _) = h.call(Method::DELETE, &format!("/v1/automations/{id}"), Some(&owner), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    eventually("the trigger cleared", || of(&config).last().is_some_and(|(p, _)| p.is_empty())).await;
}

// ---------------------------------------------------------------- time lapse

#[tokio::test]
async fn time_lapse_settings_start_stop_and_the_daily_one() {
    let h = harness().await;
    let owner = h.owner().await;
    let member = h.invite(&owner, "member").await;
    let porch = h.add_camera(&owner, PORCH).await;
    let shed = h.add_camera(&owner, BATTERY).await;
    let path = format!("/v1/cameras/{porch}/timelapse");

    let (status, t, _) = h.call(Method::GET, &path, Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK, "{t}");
    assert_eq!(
        t["settings"],
        json!({ "intervalSeconds": 10, "spanMinutes": 60, "fps": 30, "stream": "sub", "daily": null })
    );
    assert_eq!((t["running"].clone(), t["available"].as_bool()), (Value::Null, Some(true)));
    assert_eq!(h.call(Method::GET, &path, Some(&member), None).await.0, StatusCode::FORBIDDEN);
    let bad = json!({ "intervalSeconds": 10, "spanMinutes": 60, "fps": 29, "stream": "sub", "daily": null });
    assert_eq!(h.call(Method::PUT, &path, Some(&owner), Some(bad)).await.0, StatusCode::BAD_REQUEST);
    let battery = json!({ "intervalSeconds": 10, "spanMinutes": 60, "fps": 30, "stream": "sub", "daily": null });
    assert_eq!(
        h.call(Method::PUT, &format!("/v1/cameras/{shed}/timelapse"), Some(&owner), Some(battery))
            .await
            .0,
        StatusCode::CONFLICT
    );

    // By hand: a kept, growing clip in History.
    let (status, t, _) = h.call(Method::POST, &format!("{path}/start"), Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK, "{t}");
    let running = t["running"].clone();
    assert_eq!((running["scheduled"].as_bool(), running["frames"].as_u64()), (Some(false), Some(0)));
    assert_eq!(running["endsAt"], "2026-10-18T00:00:00.000Z");
    let clip_id = running["clipId"].as_str().unwrap().to_string();
    let (_, clips, _) = h.call(Method::GET, "/v1/clips", Some(&owner), None).await;
    let clip = clips["clips"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == json!(clip_id))
        .cloned()
        .unwrap();
    assert_eq!(
        (clip["timelapse"].as_bool(), clip["kept"].as_bool(), clip["recording"].as_bool()),
        (Some(true), Some(true), Some(true))
    );
    // Starting again answers the one running.
    let (_, again, _) = h.call(Method::POST, &format!("{path}/start"), Some(&owner), None).await;
    assert_eq!(again["running"]["clipId"], json!(clip_id));
    // Stopped with no frame (the fake camera sends no video): deleted.
    let (status, t, _) = h.call(Method::POST, &format!("{path}/stop"), Some(&owner), None).await;
    assert_eq!((status, t["running"].clone()), (StatusCode::OK, Value::Null));
    let (_, clip, _) = h.call(Method::GET, &format!("/v1/clips/{clip_id}/meta"), Some(&owner), None).await;
    assert_eq!(clip["error"]["code"], "not_found");

    // Every day at 23:00 for 10 minutes: it's 23:00, so it starts.
    let daily = json!({ "intervalSeconds": 5, "spanMinutes": 10, "fps": 24, "stream": "main",
                        "daily": { "start": "23:00", "timeZone": "UTC" } });
    let (status, t, _) = h.call(Method::PUT, &path, Some(&owner), Some(daily.clone())).await;
    assert_eq!((status, t["settings"].clone()), (StatusCode::OK, daily));
    let mut started = Value::Null;
    for _ in 0..300 {
        let (_, t, _) = h.call(Method::GET, &path, Some(&owner), None).await;
        if !t["running"].is_null() {
            started = t["running"].clone();
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(started["scheduled"], true, "the daily one started");
    assert_eq!(started["endsAt"], "2026-10-17T23:10:00.000Z");
    assert_eq!(started["stream"], "main");
    // Once a day: stopped, it doesn't start again today.
    h.call(Method::POST, &format!("{path}/stop"), Some(&owner), None).await;
    tokio::time::sleep(Duration::from_millis(5500)).await;
    let (_, t, _) = h.call(Method::GET, &path, Some(&owner), None).await;
    assert!(t["running"].is_null(), "{t}");
    let (_, audit, _) = h.call(Method::GET, "/v1/audit", Some(&owner), None).await;
    assert!(
        audit["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["action"] == "recordingStarted" && e["detail"] == "timelapse")
    );
}

// ---------------------------------------------------------------- a test alert

/// The setup guide's "Send test": one notice, to the asking phone only;
/// none without a push address.
#[tokio::test]
async fn a_test_alert_goes_to_the_asking_phone_only() {
    let h = harness().await;
    let owner = h.owner().await;
    let (_, body, _) = h.call(Method::POST, "/v1/devices/current/push/test", Some(&owner), None).await;
    assert_eq!(body, json!({ "sent": 0 }));

    let (endpoint, pushes) = receiver(StatusCode::CREATED).await;
    let (status, _, _) = h
        .call(Method::PUT, "/v1/devices/current/push", Some(&owner), Some(unifiedpush(&endpoint)))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, body, _) = h.call(Method::POST, "/v1/devices/current/push/test", Some(&owner), None).await;
    assert_eq!((status, body), (StatusCode::OK, json!({ "sent": 1 })));
    assert_eq!(pushes.lock().unwrap().len(), 1);
    // One a spell: a second tap at once is refused, nothing sent.
    let (status, body, _) = h.call(Method::POST, "/v1/devices/current/push/test", Some(&owner), None).await;
    assert_eq!(
        (status, body["error"]["code"].as_str()),
        (StatusCode::TOO_MANY_REQUESTS, Some("rate_limited"))
    );
    assert_eq!(pushes.lock().unwrap().len(), 1);
}
