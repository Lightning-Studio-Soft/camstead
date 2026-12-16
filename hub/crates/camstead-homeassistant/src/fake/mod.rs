//! A fake Home Assistant (feature `fake`) for tests, the example and QA,
//! shaped from Home Assistant 2026.10's own code (its WebSocket API, the
//! camera's WebRTC signalling, the registries' entries):
//!
//! - the WebSocket API at `/api/websocket`: `auth_required`, the login with
//!   the token (`auth_invalid` and a closed socket otherwise, counted),
//!   ids that must grow, `ping`, `get_config`, `get_states`,
//!   `config/entity_registry/list`, `config/device_registry/list`,
//!   `camera/capabilities`, `subscribe_entities` (a snapshot, then
//!   diffs), `camera/webrtc/offer` (`session`, an `answer` without
//!   candidates, then the candidates, as go2rtc's), `camera/webrtc/candidate`
//!   and `unsubscribe_events` (which ends a WebRTC session);
//! - the REST API: `GET /api/` and `GET /api/camera_proxy/{entity}` with
//!   `Authorization: Bearer` (`401` otherwise, counted);
//! - one WebRTC sender per session ([`sender`]): `camstead_cloudkeys`'s
//!   H.264 test pattern and a tone as Opus (or G.711 A-law).
//!
//! No real token or entity: everything here is made up.
//!
//! Controls (no login): `POST /_fake/state/{entity}/{state}` (a sensor on
//! or off, a camera unavailable, an event entity's next event), `POST
//! /_fake/ring/{entity}` (an event entity fires now), `POST /_fake/drop`
//! (every WebSocket closes), `GET /_fake/state`.

pub mod sender;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures::SinkExt;
use serde::Serialize;
use serde_json::{Value, json};
use tokio::sync::{broadcast, mpsc, oneshot, watch};

/// A JPEG's markers only: the fake's picture (nothing decodes it).
pub const JPEG: &[u8] = &[
    0xff, 0xd8, 0xff, 0xe0, 0, 16, b'J', b'F', b'I', b'F', 0, 1, 1, 0, 0, 1, 0, 1, 0, 0, 0xff, 0xd9,
];

/// The fake's sound over WebRTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sound {
    Opus,
    Pcma,
}

/// One of the fake's entities.
#[derive(Debug, Clone)]
pub struct FakeEntity {
    pub entity_id: String,
    pub state: String,
    pub attributes: Value,
    pub device_id: Option<String>,
    pub translation_key: Option<String>,
    /// Cameras: whether Home Assistant offers WebRTC for it.
    pub webrtc: bool,
}

impl FakeEntity {
    pub fn camera(id: &str, name: &str, device: Option<&str>, webrtc: bool) -> Self {
        Self {
            entity_id: id.into(),
            state: "idle".into(),
            attributes: json!({
                "friendly_name": name,
                "supported_features": 3,
                "access_token": "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0",
                "entity_picture": format!("/api/camera_proxy/{id}?token=0f1e2d3c4b5a6978"),
            }),
            device_id: device.map(str::to_string),
            translation_key: None,
            webrtc,
        }
    }

    pub fn binary(id: &str, device_class: &str, device: Option<&str>, translation_key: Option<&str>) -> Self {
        Self {
            entity_id: id.into(),
            state: "off".into(),
            attributes: json!({ "device_class": device_class, "friendly_name": id }),
            device_id: device.map(str::to_string),
            translation_key: translation_key.map(str::to_string),
            webrtc: false,
        }
    }

    pub fn doorbell_event(id: &str, device: Option<&str>) -> Self {
        Self {
            entity_id: id.into(),
            state: "2026-10-23T08:00:00.000+00:00".into(),
            attributes: json!({ "device_class": "doorbell", "event_types": ["ring"], "event_type": "ring", "friendly_name": id }),
            device_id: device.map(str::to_string),
            translation_key: None,
            webrtc: false,
        }
    }

    fn state_json(&self) -> Value {
        json!({
            "entity_id": self.entity_id,
            "state": self.state,
            "attributes": self.attributes,
            "last_changed": "2026-10-23T08:00:00.000000+00:00",
            "last_updated": "2026-10-23T08:00:00.000000+00:00",
            "context": { "id": "01KFAKE0000000000000000000", "parent_id": null, "user_id": null },
        })
    }
}

#[derive(Debug, Clone)]
pub struct Options {
    pub token: String,
    pub location: String,
    pub version: String,
    pub entities: Vec<FakeEntity>,
    /// Devices: id, manufacturer, model.
    pub devices: Vec<(String, String, String)>,
    pub sound: Sound,
    pub tls: bool,
}

impl Default for Options {
    /// A doorbell with a person sensor and a ring, a garden camera named
    /// after its motion sensor (no device), and a camera without WebRTC.
    fn default() -> Self {
        Self {
            token: "fake-ha-long-lived-token-0001".into(),
            location: "Fake Home".into(),
            version: "2026.10.2".into(),
            entities: vec![
                FakeEntity::camera("camera.front_door", "Front door", Some("dev-door"), true),
                FakeEntity::binary("binary_sensor.front_door_person", "motion", Some("dev-door"), Some("person")),
                FakeEntity::binary("binary_sensor.front_door_motion", "motion", Some("dev-door"), Some("motion")),
                FakeEntity::doorbell_event("event.front_door_ding", Some("dev-door")),
                FakeEntity::camera("camera.garden", "Garden", None, true),
                FakeEntity::binary("binary_sensor.garden_motion", "motion", None, None),
                FakeEntity::camera("camera.porch_snapshots", "Porch", None, false),
                FakeEntity::binary("binary_sensor.kitchen_window", "window", None, None),
            ],
            devices: vec![("dev-door".into(), "Reolink".into(), "Video Doorbell PoE".into())],
            sound: Sound::Opus,
            tls: false,
        }
    }
}

/// What the fake has seen.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    /// Logins refused (WebSocket `auth_invalid`, REST `401`).
    pub refused: u32,
    pub logins: u32,
    pub sockets_open: usize,
    pub offers: u32,
    pub sessions_open: usize,
    pub sessions_ended: u32,
    pub connected: u32,
    pub candidates_received: u32,
    pub subscriptions: u32,
    pub snapshots: u32,
    pub frames_sent: u64,
    pub drops: u32,
    /// Commands by type.
    pub commands: BTreeMap<String, u32>,
    pub id_reuse: u32,
}

struct Inner {
    opts: Options,
    stats: Stats,
    /// Open WebRTC sessions by (socket, subscription id).
    sessions: HashMap<(u64, u64), oneshot::Sender<()>>,
    sockets: u64,
}

pub struct Shared {
    inner: Mutex<Inner>,
    /// Entity state changes, to every socket.
    changes: broadcast::Sender<(String, String)>,
    drop: watch::Sender<u64>,
}

impl Shared {
    pub(crate) fn stat(&self, f: impl FnOnce(&mut Stats)) {
        f(&mut self.inner.lock().expect("poisoned").stats);
    }
}

pub struct FakeHa {
    pub addr: SocketAddr,
    /// The certificate's SHA-256 when it serves HTTPS.
    pub fingerprint: Option<String>,
    shared: Arc<Shared>,
}

impl FakeHa {
    pub async fn start(opts: Options) -> Self {
        Self::start_on("127.0.0.1:0".parse().expect("an address"), opts).await
    }

    pub async fn start_on(bind: SocketAddr, opts: Options) -> Self {
        let tls = opts.tls;
        let (changes, _) = broadcast::channel(256);
        let (drop, _) = watch::channel(0);
        let shared = Arc::new(Shared {
            inner: Mutex::new(Inner {
                opts,
                stats: Stats::default(),
                sessions: HashMap::new(),
                sockets: 0,
            }),
            changes,
            drop,
        });
        let app = Router::new()
            .route("/api/websocket", get(ws))
            .route("/api/", get(api_root))
            .route("/api/camera_proxy/{entity}", get(camera_proxy))
            .route("/manifest.json", get(|| async { Json(json!({ "name": "Home Assistant" })) }))
            .route("/_fake/state/{entity}/{state}", post(set_state))
            .route("/_fake/ring/{entity}", post(ring))
            .route("/_fake/drop", post(drop_all))
            .route("/_fake/state", get(state))
            .with_state(Arc::clone(&shared));
        let (addr, fingerprint) = camstead_bridge::testing::serve(app, bind, tls).await;
        Self { addr, fingerprint, shared }
    }

    /// `127.0.0.1:<port>`, as the owner would type the address.
    pub fn host(&self) -> String {
        format!("127.0.0.1:{}", self.addr.port())
    }

    pub fn token(&self) -> String {
        self.shared.inner.lock().expect("poisoned").opts.token.clone()
    }

    pub fn stats(&self) -> Stats {
        let mut s = self.shared.inner.lock().expect("poisoned").stats.clone();
        s.sessions_open = self.shared.inner.lock().expect("poisoned").sessions.len();
        s
    }

    pub fn set_state(&self, entity: &str, state: &str) {
        set(&self.shared, entity, state);
    }

    /// An event entity fires (its state becomes a new time).
    pub fn ring(&self, entity: &str) {
        fire(&self.shared, entity);
    }

    pub fn drop_sockets(&self) {
        drop_sockets(&self.shared);
    }

    pub fn set_token(&self, token: &str) {
        self.shared.inner.lock().expect("poisoned").opts.token = token.into();
    }
}

fn set(s: &Shared, entity: &str, state: &str) -> bool {
    let mut inner = s.inner.lock().expect("poisoned");
    let Some(e) = inner.opts.entities.iter_mut().find(|e| e.entity_id == entity) else {
        return false;
    };
    e.state = state.to_string();
    drop(inner);
    let _ = s.changes.send((entity.to_string(), state.to_string()));
    true
}

fn fire(s: &Shared, entity: &str) -> bool {
    // A new event's time, as the event entity's state.
    let n = s.inner.lock().expect("poisoned").stats.commands.values().sum::<u32>();
    let stamp = format!(
        "2026-10-23T09:{:02}:{:02}.{:03}+00:00",
        (n / 60) % 60,
        n % 60,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_millis())
    );
    set(s, entity, &stamp)
}

fn drop_sockets(s: &Shared) {
    s.stat(|st| st.drops += 1);
    s.drop.send_modify(|n| *n += 1);
}

async fn set_state(State(s): State<Arc<Shared>>, Path((entity, state)): Path<(String, String)>) -> StatusCode {
    if set(&s, &entity, &state) {
        StatusCode::NO_CONTENT
    } else {
        StatusCode::NOT_FOUND
    }
}

async fn ring(State(s): State<Arc<Shared>>, Path(entity): Path<String>) -> StatusCode {
    if fire(&s, &entity) {
        StatusCode::NO_CONTENT
    } else {
        StatusCode::NOT_FOUND
    }
}

async fn drop_all(State(s): State<Arc<Shared>>) -> StatusCode {
    drop_sockets(&s);
    StatusCode::NO_CONTENT
}

async fn state(State(s): State<Arc<Shared>>) -> Json<Value> {
    let inner = s.inner.lock().expect("poisoned");
    let mut st = inner.stats.clone();
    st.sessions_open = inner.sessions.len();
    let states: BTreeMap<String, String> = inner.opts.entities.iter().map(|e| (e.entity_id.clone(), e.state.clone())).collect();
    let mut v = serde_json::to_value(st).expect("stats");
    v["states"] = json!(states);
    Json(v)
}

fn bearer_ok(s: &Shared, headers: &HeaderMap) -> bool {
    let want = s.inner.lock().expect("poisoned").opts.token.clone();
    let ok = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .is_some_and(|t| t == want);
    if !ok {
        s.stat(|st| st.refused += 1);
    }
    ok
}

async fn api_root(State(s): State<Arc<Shared>>, headers: HeaderMap) -> Response {
    if !bearer_ok(&s, &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    Json(json!({ "message": "API running." })).into_response()
}

async fn camera_proxy(State(s): State<Arc<Shared>>, headers: HeaderMap, Path(entity): Path<String>) -> Response {
    if !bearer_ok(&s, &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let known = s
        .inner
        .lock()
        .expect("poisoned")
        .opts
        .entities
        .iter()
        .any(|e| e.entity_id == entity && entity.starts_with("camera."));
    if !known {
        return StatusCode::NOT_FOUND.into_response();
    }
    s.stat(|st| st.snapshots += 1);
    ([(header::CONTENT_TYPE, "image/jpeg")], JPEG).into_response()
}

async fn ws(State(s): State<Arc<Shared>>, upgrade: WebSocketUpgrade) -> Response {
    upgrade.on_upgrade(move |socket| session(s, socket))
}

fn result(id: u64, result: Value) -> Message {
    Message::text(json!({ "id": id, "type": "result", "success": true, "result": result }).to_string())
}

fn failure(id: u64, code: &str, message: &str) -> Message {
    Message::text(json!({ "id": id, "type": "result", "success": false, "error": { "code": code, "message": message } }).to_string())
}

fn event(id: u64, event: Value) -> Message {
    Message::text(json!({ "id": id, "type": "event", "event": event }).to_string())
}

/// One WebSocket client: the login, then its commands.
async fn session(s: Arc<Shared>, mut socket: WebSocket) {
    let (version, token) = {
        let inner = s.inner.lock().expect("poisoned");
        (inner.opts.version.clone(), inner.opts.token.clone())
    };
    if socket
        .send(Message::text(json!({ "type": "auth_required", "ha_version": version }).to_string()))
        .await
        .is_err()
    {
        return;
    }
    let auth = tokio::time::timeout(Duration::from_secs(10), socket.recv()).await;
    let Ok(Some(Ok(Message::Text(t)))) = auth else { return };
    let v: Value = serde_json::from_str(t.as_str()).unwrap_or(Value::Null);
    if v["type"] != "auth" || v["access_token"].as_str() != Some(token.as_str()) {
        s.stat(|st| st.refused += 1);
        let _ = socket
            .send(Message::text(
                json!({ "type": "auth_invalid", "message": "Invalid access token or password" }).to_string(),
            ))
            .await;
        let _ = socket.close().await;
        return;
    }
    let _ = socket
        .send(Message::text(json!({ "type": "auth_ok", "ha_version": version }).to_string()))
        .await;
    let me = {
        let mut inner = s.inner.lock().expect("poisoned");
        inner.stats.logins += 1;
        inner.stats.sockets_open += 1;
        inner.sockets += 1;
        inner.sockets
    };
    let (out_tx, mut out_rx) = mpsc::channel::<Message>(256);
    let mut changes = s.changes.subscribe();
    let mut drops = s.drop.subscribe();
    drops.mark_unchanged();
    // subscribe_entities: id → its entities.
    let mut watching: HashMap<u64, HashSet<String>> = HashMap::new();
    let mut last_id = 0u64;
    loop {
        tokio::select! {
            m = socket.recv() => {
                let Some(Ok(m)) = m else { break };
                let Message::Text(t) = m else { continue };
                let Ok(cmd) = serde_json::from_str::<Value>(t.as_str()) else { continue };
                let id = cmd["id"].as_u64().unwrap_or(0);
                if id <= last_id {
                    s.stat(|st| st.id_reuse += 1);
                    let _ = out_tx.send(failure(id, "id_reuse", "Identifier values have to increase.")).await;
                    continue;
                }
                last_id = id;
                command(&s, me, id, &cmd, &out_tx, &mut watching).await;
            }
            Some(m) = out_rx.recv() => {
                if socket.send(m).await.is_err() {
                    break;
                }
            }
            c = changes.recv() => {
                let Ok((entity, state)) = c else { continue };
                for (sub, ids) in &watching {
                    if ids.contains(&entity) {
                        let diff = json!({ "c": { entity.clone(): { "+": { "s": state, "lc": 1_792_700_000.5 } } } });
                        let _ = out_tx.send(event(*sub, diff)).await;
                    }
                }
            }
            _ = drops.changed() => break,
        }
    }
    let _ = socket.close().await;
    // Closing the socket ends its WebRTC sessions.
    let mut inner = s.inner.lock().expect("poisoned");
    inner.stats.sockets_open = inner.stats.sockets_open.saturating_sub(1);
    let keys: Vec<(u64, u64)> = inner.sessions.keys().filter(|(sock, _)| *sock == me).copied().collect();
    for k in keys {
        inner.sessions.remove(&k);
    }
}

async fn command(
    s: &Arc<Shared>,
    me: u64,
    id: u64,
    cmd: &Value,
    out: &mpsc::Sender<Message>,
    watching: &mut HashMap<u64, HashSet<String>>,
) {
    let kind = cmd["type"].as_str().unwrap_or_default().to_string();
    s.stat(|st| *st.commands.entry(kind.clone()).or_default() += 1);
    let (entities, devices, location, version, sound) = {
        let inner = s.inner.lock().expect("poisoned");
        (
            inner.opts.entities.clone(),
            inner.opts.devices.clone(),
            inner.opts.location.clone(),
            inner.opts.version.clone(),
            inner.opts.sound,
        )
    };
    let reply = match kind.as_str() {
        "ping" => Message::text(json!({ "id": id, "type": "pong" }).to_string()),
        "get_config" => result(
            id,
            json!({ "location_name": location, "version": version, "time_zone": "UTC", "state": "RUNNING" }),
        ),
        "get_states" => result(id, json!(entities.iter().map(FakeEntity::state_json).collect::<Vec<_>>())),
        "config/entity_registry/list" => result(
            id,
            json!(
                entities
                    .iter()
                    .filter(|e| e.device_id.is_some() || e.translation_key.is_some())
                    .map(|e| json!({
                        "entity_id": e.entity_id, "device_id": e.device_id, "translation_key": e.translation_key,
                        "original_name": null, "disabled_by": null, "platform": "fake", "unique_id": format!("u-{}", e.entity_id),
                    }))
                    .collect::<Vec<_>>()
            ),
        ),
        "config/device_registry/list" => result(
            id,
            json!(
                devices
                    .iter()
                    .map(|(d, m, model)| json!({ "id": d, "manufacturer": m, "model": model, "name": model, "disabled_by": null }))
                    .collect::<Vec<_>>()
            ),
        ),
        "camera/capabilities" => {
            let e = entities.iter().find(|e| Some(e.entity_id.as_str()) == cmd["entity_id"].as_str());
            match e {
                Some(e) => result(
                    id,
                    json!({ "frontend_stream_types": if e.webrtc { json!(["hls", "web_rtc"]) } else { json!(["hls"]) } }),
                ),
                None => failure(id, "not_found", "Camera not found"),
            }
        }
        "subscribe_entities" => {
            let ids: HashSet<String> = cmd["entity_ids"]
                .as_array()
                .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
                .unwrap_or_default();
            s.stat(|st| st.subscriptions += 1);
            let _ = out.send(result(id, Value::Null)).await;
            let snap: serde_json::Map<String, Value> = entities
                .iter()
                .filter(|e| ids.contains(&e.entity_id))
                .map(|e| {
                    (
                        e.entity_id.clone(),
                        json!({ "s": e.state, "a": e.attributes, "c": "01KFAKE", "lc": 1_792_700_000.0 }),
                    )
                })
                .collect();
            watching.insert(id, ids);
            event(id, json!({ "a": snap }))
        }
        "unsubscribe_events" => {
            let sub = cmd["subscription"].as_u64().unwrap_or(0);
            watching.remove(&sub);
            if s.inner.lock().expect("poisoned").sessions.remove(&(me, sub)).is_some() {
                tracing::debug!(sub, "fake HA: a WebRTC session closed by unsubscribing");
            }
            result(id, Value::Null)
        }
        "camera/webrtc/offer" => {
            let e = entities.iter().find(|e| Some(e.entity_id.as_str()) == cmd["entity_id"].as_str());
            match e {
                None => failure(id, "not_found", "Camera not found"),
                Some(e) if !e.webrtc => failure(
                    id,
                    "webrtc_offer_failed",
                    "Camera does not support WebRTC, frontend_stream_types=['hls']",
                ),
                Some(_) => {
                    s.stat(|st| st.offers += 1);
                    let offer = cmd["offer"].as_str().unwrap_or_default().to_string();
                    let _ = out.send(result(id, Value::Null)).await;
                    let session_id = format!("01KFAKESESSION{me:04}{id:06}");
                    let _ = out.send(event(id, json!({ "type": "session", "session_id": session_id }))).await;
                    match sender::start(Arc::clone(s), &offer, sound).await {
                        Ok(answer) => {
                            s.inner.lock().expect("poisoned").sessions.insert((me, id), answer.stop);
                            let _ = out.send(event(id, json!({ "type": "answer", "answer": answer.sdp }))).await;
                            for c in answer.candidates {
                                let _ = out
                                    .send(event(
                                        id,
                                        json!({ "type": "candidate", "candidate": { "candidate": c, "sdpMLineIndex": 0 } }),
                                    ))
                                    .await;
                            }
                            return;
                        }
                        Err(why) => event(id, json!({ "type": "error", "code": "go2rtc_webrtc_offer_failed", "message": why })),
                    }
                }
            }
        }
        "camera/webrtc/candidate" => {
            s.stat(|st| st.candidates_received += 1);
            result(id, Value::Null)
        }
        _ => failure(id, "unknown_command", "Unknown command."),
    };
    let _ = out.send(reply).await;
}
