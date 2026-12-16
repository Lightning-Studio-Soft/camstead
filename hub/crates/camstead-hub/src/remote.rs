//! Remote access (`contracts/signaling.md`): keep an outbound connection to
//! the rendezvous, accept signed offers from paired devices, and serve the
//! hub API over the WebRTC data channel that results.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use aws_lc_rs::hmac;
use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};
use axum::body::Body;
use axum::http::{Method, Request};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use camstead_core::access::GuestState;
use camstead_core::api::{CloudStatus, IceConfig, Platform, WsMessage};
use camstead_media::TunnelEvent;
use futures::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::{broadcast, mpsc, watch};
use tokio_tungstenite::tungstenite::Message;
use tower::ServiceExt;
use tracing::{debug, info, warn};

use camstead_store::DeviceRecord;

use crate::access::GUEST_ENDED;
use crate::audit::Actor;
use crate::state::AppState;

/// Raw bytes per data-channel response part (base64 makes it ~48 KiB).
const PART_BYTES: usize = 36 * 1024;
/// Bounded buffering for v1 event clips (up to two minutes).
const MAX_RESPONSE_BYTES: usize = 64 * 1024 * 1024;
/// An envelope older than this is rejected (replay protection).
const MAX_ENVELOPE_AGE_SECS: i64 = 60;

/// Set on requests that arrive through a remote session; the API's auth
/// extractor trusts it (external requests can't set extensions).
#[derive(Debug, Clone)]
pub struct TunnelDevice(pub String);

/// The remote session a tunnelled request came through, next to
/// [`TunnelDevice`] (the video rule asks whether it runs over a relay).
#[derive(Debug, Clone)]
pub struct TunnelSession(pub String);

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Envelope {
    from: String,
    seq: u64,
    sent_at: String,
    body: String,
    signature: String,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum Body_ {
    Offer {
        sdp: String,
    },
    Answer {
        #[allow(dead_code)]
        sdp: String,
    },
    /// A phone says where it is without opening a session (geofencing in
    /// the background); the hub answers with an `ack`.
    Presence {
        home: bool,
    },
    Ack {},
    Bye {},
    /// A phone asks for ICE servers before its offer (ADR 0015); the hub
    /// answers with `GET /v1/ice`'s `IceConfig` and no session.
    Ice {},
    /// A phone with an invite pairs away from home (envelope `from: "pair"`,
    /// signed with the new `public_key`).
    #[serde(rename_all = "camelCase")]
    Pair {
        public_key: String,
        device_name: String,
        platform: Platform,
        token_hash: String,
        proof: String,
        /// The access requests the app understands (ADR 0107): with a
        /// console code on a hub that has an owner, it asks for approval.
        #[serde(default)]
        requests: Option<u32>,
    },
    /// A phone waiting for approval away from home asks where its request
    /// stands (envelope `from: "pair"`, signed with the request's key).
    #[serde(rename = "pairStatus", rename_all = "camelCase")]
    PairStatus {
        request_id: String,
    },
}

/// The envelope `from` of a pairing request (there's no device id yet).
pub const PAIR_FROM: &str = "pair";

/// What a pairing proof's HMAC covers (`signaling.md`).
pub fn pair_message(session_id: &str, public_key: &str, token_hash: &str) -> String {
    format!("camstead-pair:{session_id}:{public_key}:{token_hash}")
}

/// HMAC-SHA256 keyed with SHA-256(code), i.e. the raw bytes of the hex hash
/// the hub stores, so the hub never needs the code itself.
pub fn pair_key(code_hash_hex: &str) -> Option<hmac::Key> {
    let raw = hex::decode(code_hash_hex).ok().filter(|k| k.len() == 32)?;
    Some(hmac::Key::new(hmac::HMAC_SHA256, &raw))
}

/// Session ids of presence reports already applied, so a captured report
/// can't be replayed while it is still fresh.
struct Replay(Mutex<HashMap<String, chrono::DateTime<chrono::Utc>>>);

impl Replay {
    /// True the first time [id] is seen within the envelope age window.
    fn first(&self, id: &str, now: chrono::DateTime<chrono::Utc>) -> bool {
        let mut seen = self.0.lock().expect("poisoned");
        seen.retain(|_, at| (now - *at).num_seconds() <= 2 * MAX_ENVELOPE_AGE_SECS);
        seen.insert(id.to_string(), now).is_none()
    }
}

static PRESENCE_SEEN: std::sync::LazyLock<Replay> = std::sync::LazyLock::new(|| Replay(Mutex::default()));
static ICE_SEEN: std::sync::LazyLock<Replay> = std::sync::LazyLock::new(|| Replay(Mutex::default()));
static PAIR_STATUS_SEEN: std::sync::LazyLock<Replay> = std::sync::LazyLock::new(|| Replay(Mutex::default()));
static CONNECT_SEEN: std::sync::LazyLock<Replay> = std::sync::LazyLock::new(|| Replay(Mutex::default()));

pub fn envelope_message(session_id: &str, seq: u64, body: &str) -> String {
    format!("camstead-rv:{session_id}:{seq}:{body}")
}

pub fn hello_message(nonce: &str) -> String {
    format!("camstead-rv-hub:{nonce}")
}

/// `http(s)://host[:port]` or `ws(s)://…` → the hub's rendezvous URL.
pub fn rendezvous_url(cloud_url: &str) -> String {
    let base = cloud_url.trim_end_matches('/');
    let base = if let Some(rest) = base.strip_prefix("https://") {
        format!("wss://{rest}")
    } else if let Some(rest) = base.strip_prefix("http://") {
        format!("ws://{rest}")
    } else {
        base.to_string()
    };
    format!("{base}/v1/hub?role=hub")
}

/// Start the API tunnel, and the rendezvous connection whenever the hub's
/// cloud setting names a helper (`crate::cloud`); a change of helper
/// reconnects, "off" disconnects.
pub fn spawn(state: AppState, mut helper: watch::Receiver<Option<String>>, tunnel_rx: mpsc::Receiver<TunnelEvent>) {
    let sessions: Arc<Mutex<HashMap<String, tokio::task::JoinHandle<()>>>> = Arc::default();
    tokio::spawn(tunnel_loop(state.clone(), tunnel_rx, Arc::clone(&sessions)));
    tokio::spawn(async move {
        loop {
            let base = helper.borrow_and_update().clone();
            match base {
                Some(base) => {
                    tokio::select! {
                        _ = rendezvous_loop(&state, &base) => {}
                        changed = helper.changed() => if changed.is_err() { break },
                    }
                }
                None => {
                    state.cloud.set_status(CloudStatus::Off);
                    if helper.changed().await.is_err() {
                        break;
                    }
                }
            }
        }
    });
}

/// The rendezvous URL for this helper: what `GET /v1/helper` names (hosted,
/// the WebSocket API is its own endpoint), else the helper's own
/// `/v1/hub` path (older helpers).
pub async fn discover(http: &reqwest::Client, base: &str) -> String {
    let url = format!("{}/v1/helper", base.trim_end_matches('/'));
    let found = async {
        let v: Value = http.get(&url).send().await.ok()?.error_for_status().ok()?.json().await.ok()?;
        let rv = v["rendezvousUrl"].as_str()?.trim_end_matches('/').to_string();
        (rv.starts_with("wss://") || rv.starts_with("ws://")).then_some(rv)
    }
    .await;
    match found {
        Some(rv) => hub_role(&rv),
        None => rendezvous_url(base),
    }
}

/// The helper's URL with `?role=hub`, after a path. A custom domain's URL
/// (`wss://rendezvous.mycamstead.com`, contracts/fixtures/signaling/helper.json)
/// has none, and API Gateway refuses `GET ?role=hub` with 400: the WebSocket
/// client sends the path as it is.
fn hub_role(rv: &str) -> String {
    let rest = rv.split_once("://").map_or(rv, |(_, rest)| rest);
    let slash = if rest.contains('/') { "" } else { "/" };
    format!("{rv}{slash}?role=hub")
}

/// The rendezvous's WebSocket TLS on the hub's roots (`camstead_core::tls`);
/// tungstenite's own (Mozilla's) if that configuration can't be made.
fn ws_tls() -> Option<tokio_tungstenite::Connector> {
    camstead_core::tls::client_config().ok().map(tokio_tungstenite::Connector::Rustls)
}

async fn rendezvous_loop(state: &AppState, base: &str) {
    let http = camstead_core::tls::http_client(|b| b.timeout(Duration::from_secs(10)));
    let mut attempt = 0u32;
    loop {
        state.cloud.set_status(CloudStatus::Connecting);
        let url = discover(&http, base).await;
        match tokio_tungstenite::connect_async_tls_with_config(url.as_str(), None, false, ws_tls()).await {
            Ok((ws, _)) => {
                attempt = 0;
                match run_connection(state, ws).await {
                    Ok(()) => info!("rendezvous closed; reconnecting"),
                    Err(e) => warn!("rendezvous: {e}; reconnecting"),
                }
            }
            Err(e) => {
                attempt += 1;
                if attempt <= 2 || attempt.is_power_of_two() {
                    warn!(url, "can't reach rendezvous: {e}");
                }
            }
        }
        let wait = [1, 2, 5, 10, 30][(attempt as usize).min(4)];
        tokio::time::sleep(Duration::from_secs(wait)).await;
    }
}

type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn run_connection(state: &AppState, ws: Ws) -> anyhow::Result<()> {
    let (mut tx, mut rx) = ws.split();

    // 1. Challenge (on API Gateway it can be late: nudge with a ping after 2 s).
    let mut nonce = None;
    for _ in 0..5 {
        match tokio::time::timeout(Duration::from_secs(2), rx.next()).await {
            Ok(Some(Ok(Message::Text(t)))) => {
                let v: Value = serde_json::from_str(&t)?;
                if v["type"] == "challenge" {
                    nonce = v["nonce"].as_str().map(str::to_string);
                    break;
                }
            }
            Ok(Some(Ok(_))) => {}
            Ok(Some(Err(e))) => return Err(e.into()),
            Ok(None) => anyhow::bail!("closed before challenge"),
            Err(_) => tx.send(Message::Text(json!({ "type": "ping" }).to_string().into())).await?,
        }
    }
    let nonce = nonce.ok_or_else(|| anyhow::anyhow!("no challenge"))?;

    // 2. Hello, signed with the hub key.
    let hello = json!({
        "type": "hello",
        "hubId": state.identity.hub_id,
        "publicKey": state.identity.public_key,
        "signature": state.identity.sign(hello_message(&nonce).as_bytes()),
        "version": crate::state::VERSION,
    });
    tx.send(Message::Text(hello.to_string().into())).await?;

    let (out_tx, mut out_rx) = mpsc::channel::<Value>(32);
    let mut ping = tokio::time::interval(Duration::from_secs(300));
    ping.tick().await;
    loop {
        tokio::select! {
            msg = rx.next() => {
                let text = match msg {
                    Some(Ok(Message::Text(t))) => t,
                    Some(Ok(Message::Close(_))) | None => return Ok(()),
                    Some(Ok(_)) => continue,
                    Some(Err(e)) => return Err(e.into()),
                };
                let v: Value = match serde_json::from_str(&text) { Ok(v) => v, Err(_) => continue };
                match v["type"].as_str() {
                    Some("ready") => {
                        state.cloud.set_status(CloudStatus::Online);
                        info!("rendezvous ready: remote access on");
                        // A plan notice sent while the hub was away is lost:
                        // each (re)connection asks once.
                        let state = state.clone();
                        tokio::spawn(async move { crate::cloud_plan::recheck(&state).await });
                    }
                    // The owner's plan may have changed (contracts/signaling.md):
                    // the hub asks for it, and for all that follows it.
                    Some("plan") => {
                        info!("the cloud says the owner's plan changed");
                        state.homes.plan_moved.notify_one();
                    }
                    Some("connect") => {
                        let (state, out) = (state.clone(), out_tx.clone());
                        tokio::spawn(async move {
                            if let Err(e) = handle_connect(&state, &v, &out).await {
                                warn!("remote session refused: {e}");
                            }
                        });
                    }
                    Some("signal") => handle_signal(state, &v).await,
                    Some("error") => {
                        let code = v["code"].as_str().unwrap_or("?");
                        warn!(code, session = ?v["sessionId"].as_str(), "rendezvous error");
                        if matches!(code, "replaced" | "hub_key_mismatch" | "bad_signature") {
                            anyhow::bail!("rendezvous refused this hub: {code}");
                        }
                    }
                    _ => {}
                }
            }
            Some(frame) = out_rx.recv() => tx.send(Message::Text(frame.to_string().into())).await?,
            _ = ping.tick() => tx.send(Message::Text(json!({ "type": "ping" }).to_string().into())).await?,
        }
    }
}

/// Check an envelope's signature with `public_key` (base64url) and its age.
fn verify_envelope(state: &AppState, session_id: &str, env: &Envelope, public_key: &str) -> anyhow::Result<()> {
    let key = URL_SAFE_NO_PAD.decode(public_key.trim_end_matches('='))?;
    if key.len() != 32 {
        anyhow::bail!("bad public key");
    }
    let sig = URL_SAFE_NO_PAD.decode(env.signature.trim_end_matches('='))?;
    UnparsedPublicKey::new(&ED25519, key)
        .verify(envelope_message(session_id, env.seq, &env.body).as_bytes(), &sig)
        .map_err(|_| anyhow::anyhow!("bad envelope signature"))?;
    let sent = chrono::DateTime::parse_from_rfc3339(&env.sent_at)?.with_timezone(&chrono::Utc);
    if (state.clock.now() - sent).num_seconds().abs() > MAX_ENVELOPE_AGE_SECS {
        anyhow::bail!("stale envelope");
    }
    Ok(())
}

fn decode_body(env: &Envelope) -> anyhow::Result<Body_> {
    Ok(serde_json::from_slice(&URL_SAFE_NO_PAD.decode(env.body.trim_end_matches('='))?)?)
}

/// Verify a device's signed envelope; returns (device, body).
fn open_envelope(state: &AppState, session_id: &str, envelope: &Value) -> anyhow::Result<(DeviceRecord, Body_)> {
    let env: Envelope = serde_json::from_value(envelope.clone())?;
    let device = state
        .store
        .device(&env.from)?
        .ok_or_else(|| anyhow::anyhow!("unknown device {}", env.from))?;
    let key = device
        .public_key
        .as_deref()
        .ok_or_else(|| anyhow::anyhow!("device {} has no public key", env.from))?;
    verify_envelope(state, session_id, &env, key)?;
    Ok((device, decode_body(&env)?))
}

/// Pairing away from home (`signaling.md`): the envelope is signed with the
/// new device's key, and the proof shows it knows an unexpired code without
/// revealing it. Returns the Body to answer with; refuses (no answer) what
/// isn't a well-formed, signed, fresh request.
async fn pair_remote(state: &AppState, session_id: &str, env: &Envelope) -> anyhow::Result<Value> {
    let now = state.clock.now();
    if !state.access.pair_attempt(now) {
        warn!("pairing through the rendezvous: too many attempts");
        return Ok(json!({ "kind": "error", "code": "rate_limited" }));
    }
    let Body_::Pair {
        public_key,
        device_name,
        platform,
        token_hash,
        proof,
        requests,
    } = decode_body(env)?
    else {
        anyhow::bail!("a pairing envelope without a pair body");
    };
    verify_envelope(state, session_id, env, &public_key)?;
    if !crate::pair_requests::valid_token_hash(&token_hash) {
        anyhow::bail!("tokenHash isn't 64 lowercase hex");
    }
    let invalid = json!({ "kind": "error", "code": "pairing_code_invalid" });
    let Ok(proof) = URL_SAFE_NO_PAD.decode(proof.trim_end_matches('=')) else {
        return Ok(invalid);
    };
    let message = pair_message(session_id, &public_key, &token_hash);
    // Every code is checked (constant-time each), whichever matches.
    let mut matched = None;
    for hash in state.store.pairing_code_hashes(&now)? {
        if let Some(key) = pair_key(&hash)
            && hmac::verify(&key, message.as_bytes(), &proof).is_ok()
        {
            matched = Some(hash);
        }
    }
    let Some((hash, peeked)) = matched
        .map(|h| state.store.peek_pairing_code(&h, &now).map(|g| g.map(|g| (h, g))))
        .transpose()?
        .flatten()
    else {
        info!("pairing through the rendezvous: no such code");
        return Ok(invalid);
    };
    // A console code on a hub that has an owner: an access request (ADR 0107).
    if peeked.role.is_none() && state.store.device_count()? > 0 {
        if requests.unwrap_or(0) < 1 {
            return Ok(json!({ "kind": "error", "code": "approval_needed" }));
        }
        return Ok(
            match crate::pair_requests::start(state, &hash, &device_name, platform, &public_key, &token_hash, true) {
                Ok(r) => with_kind("requested", &r)?,
                Err(e) if e.code == "rate_limited" || e.code == "pairing_code_invalid" => json!({ "kind": "error", "code": e.code }),
                Err(e) => anyhow::bail!("access request: {}", e.message),
            },
        );
    }
    let Some(grant) = state.store.take_pairing_code(&hash, &now)? else {
        return Ok(invalid);
    };
    let device = crate::people::pair_device(state, grant, &device_name, platform, Some(public_key), &token_hash)
        .map_err(|e| anyhow::anyhow!("pairing: {}", e.message))?;
    info!(device = %device.name, role = device.role.as_str(), "paired through the rendezvous");
    Ok(json!({ "kind": "paired", "deviceId": device.id, "role": device.role, "hub": state.hub() }))
}

fn seal_envelope(state: &AppState, session_id: &str, seq: u64, body: &Value) -> Value {
    let body = URL_SAFE_NO_PAD.encode(body.to_string());
    json!({
        "from": state.identity.hub_id,
        "seq": seq,
        "sentAt": camstead_core::time::format(&state.clock.now()),
        "signature": state.identity.sign(envelope_message(session_id, seq, &body).as_bytes()),
        "body": body,
    })
}

/// The Body answering an `ice` request: the `IceConfig` plus `"kind": "ice"`
/// (`signaling.md`, "ICE through the rendezvous").
pub fn ice_reply(config: &IceConfig) -> anyhow::Result<Value> {
    with_kind("ice", config)
}

/// A wire type's JSON object plus `"kind"`.
fn with_kind<T: Serialize>(kind: &str, value: &T) -> anyhow::Result<Value> {
    let mut body = serde_json::to_value(value)?;
    body.as_object_mut()
        .ok_or_else(|| anyhow::anyhow!("{kind} isn't an object"))?
        .insert("kind".into(), json!(kind));
    Ok(body)
}

/// Where an access request stands, away from home (`signaling.md`, "Waiting
/// for approval away from home"): the envelope is signed with the key the
/// request was made with; the answer is `GET /v1/pair/requests/{id}`'s plus
/// `"kind": "pairStatus"`. An unknown request gets no answer.
fn pair_status_remote(state: &AppState, session_id: &str, env: &Envelope, request_id: &str) -> anyhow::Result<Value> {
    let request = state
        .store
        .pair_request(request_id)?
        .ok_or_else(|| anyhow::anyhow!("no access request {request_id}"))?;
    verify_envelope(state, session_id, env, &request.public_key)?;
    if !PAIR_STATUS_SEEN.first(&format!("{}:{session_id}", state.identity.hub_id), state.clock.now()) {
        anyhow::bail!("pairStatus replayed");
    }
    with_kind("pairStatus", &crate::pair_requests::status(&request, &state.clock.now()))
}

/// A device's `connect` frame from the rendezvous: an offer opens a remote
/// session, a presence report is applied and acknowledged, an ICE request
/// gets the device's ICE servers.
pub async fn handle_connect(state: &AppState, frame: &Value, out: &mpsc::Sender<Value>) -> anyhow::Result<()> {
    let session_id = frame["sessionId"].as_str().ok_or_else(|| anyhow::anyhow!("no sessionId"))?;
    if !camstead_core::ids::is_id(session_id) && session_id.len() > 64 {
        anyhow::bail!("bad sessionId");
    }
    if frame["envelope"]["from"] == PAIR_FROM {
        let env: Envelope = serde_json::from_value(frame["envelope"].clone())?;
        let reply = match decode_body(&env)? {
            Body_::PairStatus { request_id } => pair_status_remote(state, session_id, &env, &request_id)?,
            _ => pair_remote(state, session_id, &env).await?,
        };
        let env = seal_envelope(state, session_id, 1, &reply);
        out.send(json!({ "type": "signal", "sessionId": session_id, "envelope": env }))
            .await?;
        return Ok(());
    }
    let (device, body) = open_envelope(state, session_id, &frame["envelope"])?;
    let seen_key = format!("{}:{session_id}", state.identity.hub_id);
    let reply = match body {
        Body_::Offer { sdp } => {
            if !CONNECT_SEEN.first(&seen_key, state.clock.now()) {
                anyhow::bail!("offer replayed");
            }
            let answer = state.engine.open_remote(session_id, &device.id, &sdp).await?;
            state.remote_opened(session_id, &device.id);
            info!(session = session_id, device = device.id, "remote session accepted");
            json!({ "kind": "answer", "sdp": answer })
        }
        Body_::Presence { home } => {
            // Viewers' and guests' presence never counts for Home/Away.
            if !device.role.controls() {
                anyhow::bail!("a {} can't report presence", device.role.as_str());
            }
            if !PRESENCE_SEEN.first(&seen_key, state.clock.now()) {
                anyhow::bail!("presence report replayed");
            }
            state.set_presence(&device.id, &device.name, Some(home))?;
            info!(device = device.id, home, "presence through the rendezvous");
            json!({ "kind": "ack" })
        }
        Body_::Ice {} => {
            if !ICE_SEEN.first(&seen_key, state.clock.now()) {
                anyhow::bail!("ice request replayed");
            }
            match state.grant(&device)?.state() {
                GuestState::Active => {
                    let reply = ice_reply(&state.ice(&device.id).await)?;
                    info!(device = device.id, "ice servers through the rendezvous");
                    reply
                }
                // As the API answers a guest out of hours (`403 outside_hours`).
                GuestState::OutsideHours { .. } => json!({ "kind": "error", "code": "outside_hours" }),
                GuestState::Ended => {
                    state.remove_device(&device.id, Actor::Hub(GUEST_ENDED)).await?;
                    anyhow::bail!("guest access ended");
                }
            }
        }
        _ => anyhow::bail!("connect without an offer, presence or ice"),
    };
    let env = seal_envelope(state, session_id, 1, &reply);
    out.send(json!({ "type": "signal", "sessionId": session_id, "envelope": env }))
        .await?;
    Ok(())
}

async fn handle_signal(state: &AppState, frame: &Value) {
    let Some(session_id) = frame["sessionId"].as_str() else { return };
    match open_envelope(state, session_id, &frame["envelope"]) {
        Ok((_, Body_::Bye {})) => state.engine.close_viewer(session_id).await,
        Ok(_) => debug!(session = session_id, "ignoring signal"),
        Err(e) => warn!(session = session_id, "bad signal: {e}"),
    }
}

// ---------------------------------------------------------------- API tunnel

#[derive(Debug, Deserialize)]
struct TunnelRequest {
    id: u64,
    method: String,
    path: String,
    #[serde(default)]
    body: Option<Value>,
    /// The request's `Range` (`bytes=a-b`): a video over the 64 MiB bound
    /// comes in parts (2026-10-17).
    #[serde(default)]
    range: Option<String>,
}

async fn tunnel_loop(state: AppState, mut rx: mpsc::Receiver<TunnelEvent>, live: Arc<Mutex<HashMap<String, tokio::task::JoinHandle<()>>>>) {
    while let Some(ev) = rx.recv().await {
        match ev {
            TunnelEvent::Message {
                session_id,
                device_id,
                text,
            } => {
                let state = state.clone();
                let live = Arc::clone(&live);
                tokio::spawn(async move {
                    let req: TunnelRequest = match serde_json::from_str(&text) {
                        Ok(r) => r,
                        Err(e) => {
                            debug!("bad tunnel frame: {e}");
                            return;
                        }
                    };
                    if req.method == "GET" && req.path == "/v1/ws" {
                        // Live updates over the channel instead of a WebSocket.
                        let task = tokio::spawn(forward_ws(
                            state.clone(),
                            session_id.clone(),
                            device_id.clone(),
                            state.ws.subscribe(),
                        ));
                        if let Some(old) = live.lock().expect("poisoned").insert(session_id.clone(), task) {
                            old.abort();
                        }
                        send_parts(&state, &session_id, req.id, 200, "application/json", b"{}").await;
                        return;
                    }
                    let (status, ctype, bytes) = dispatch(&state, &session_id, &device_id, &req).await;
                    send_parts(&state, &session_id, req.id, status, &ctype, &bytes).await;
                });
            }
            TunnelEvent::Closed { session_id } => {
                state.remote_closed(&session_id);
                if let Some(task) = live.lock().expect("poisoned").remove(&session_id) {
                    task.abort();
                }
            }
        }
    }
}

async fn dispatch(state: &AppState, session_id: &str, device_id: &str, req: &TunnelRequest) -> (u16, String, Vec<u8>) {
    let method = Method::from_bytes(req.method.as_bytes()).unwrap_or(Method::GET);
    let body = match &req.body {
        Some(v) if !v.is_null() => Body::from(v.to_string()),
        _ => Body::empty(),
    };
    let mut builder = Request::builder()
        .method(method)
        .uri(&req.path)
        .header("content-type", "application/json");
    if let Some(range) = req
        .range
        .as_deref()
        .filter(|r| r.len() <= 64 && r.starts_with("bytes=") && r.bytes().all(|b| b.is_ascii_graphic()))
    {
        builder = builder.header("range", range);
    }
    let built = builder.body(body);
    let mut request = match built {
        Ok(r) => r,
        Err(_) => {
            return (
                400,
                "application/json".into(),
                br#"{"error":{"code":"invalid_request","message":"bad path"}}"#.to_vec(),
            );
        }
    };
    request.extensions_mut().insert(TunnelDevice(device_id.to_string()));
    request.extensions_mut().insert(TunnelSession(session_id.to_string()));
    let started = std::time::Instant::now();
    let resp = match crate::api::router(state.clone()).oneshot(request).await {
        Ok(r) => r,
        Err(never) => match never {},
    };
    let status = resp.status().as_u16();
    // The path without its query (tokens never travel in paths; queries
    // may carry stream names and dates only, but stay out of logs anyway).
    let path = req.path.split('?').next().unwrap_or_default();
    debug!(method = %req.method, path, status, ms = started.elapsed().as_millis() as u64, "tunnel request");
    let ctype = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/octet-stream")
        .to_string();
    collect_response(status, ctype, resp.into_body(), MAX_RESPONSE_BYTES).await
}

async fn collect_response(status: u16, ctype: String, body: Body, limit: usize) -> (u16, String, Vec<u8>) {
    match axum::body::to_bytes(body, limit).await {
        Ok(bytes) => (status, ctype, bytes.to_vec()),
        // Never acknowledge a failed/oversize clip as an empty successful
        // download: the app would cache it as if it were the full recording.
        Err(_) => (
            502,
            "application/json".into(),
            br#"{"error":{"code":"remote_body_unavailable","message":"Could not transfer response"}}"#.to_vec(),
        ),
    }
}

async fn send_parts(state: &AppState, session_id: &str, id: u64, status: u16, ctype: &str, bytes: &[u8]) {
    let chunks: Vec<&[u8]> = if bytes.is_empty() {
        vec![&[][..]]
    } else {
        bytes.chunks(PART_BYTES).collect()
    };
    let parts = chunks.len();
    for (part, chunk) in chunks.into_iter().enumerate() {
        let frame =
            json!({ "id": id, "status": status, "contentType": ctype, "part": part, "parts": parts, "data": STANDARD.encode(chunk) });
        state.engine.send_channel(session_id, frame.to_string()).await;
    }
}

/// Live updates over the channel, each passed through the device's current
/// grant (`crate::access`). A removed device's session closes.
async fn forward_ws(state: AppState, session_id: String, device_id: String, mut rx: broadcast::Receiver<WsMessage>) {
    let Some(mut grant) = crate::access::LiveGrant::open(&state, &device_id) else {
        state.engine.close_viewer(&session_id).await;
        return;
    };
    loop {
        tokio::select! {
            msg = rx.recv() => match msg {
                Ok(msg) => match grant.view(&msg) {
                    Ok(Some(msg)) => {
                        let frame = json!({ "ws": msg });
                        state.engine.send_channel(&session_id, frame.to_string()).await;
                    }
                    Ok(None) => {}
                    Err(_) => break,
                },
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => return,
            },
            gone = grant.changed() => if gone.is_err() { break },
        }
    }
    state.engine.close_viewer(&session_id).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rendezvous_urls() {
        assert_eq!(rendezvous_url("http://127.0.0.1:8787"), "ws://127.0.0.1:8787/v1/hub?role=hub");
        assert_eq!(
            rendezvous_url("https://rv.camstead.example/"),
            "wss://rv.camstead.example/v1/hub?role=hub"
        );
        assert_eq!(rendezvous_url("wss://x"), "wss://x/v1/hub?role=hub");
    }

    #[test]
    fn the_helpers_url_gets_a_path_before_the_role() {
        // A custom domain names the stage at its root: no path at all.
        assert_eq!(
            hub_role("wss://rendezvous.mycamstead.com"),
            "wss://rendezvous.mycamstead.com/?role=hub"
        );
        assert_eq!(
            hub_role("wss://abc.execute-api.us-east-1.amazonaws.com/v1"),
            "wss://abc.execute-api.us-east-1.amazonaws.com/v1?role=hub"
        );
        assert_eq!(
            hub_role("ws://10.0.2.2:8787/v1/rendezvous"),
            "ws://10.0.2.2:8787/v1/rendezvous?role=hub"
        );
    }

    #[test]
    fn signing_inputs_match_the_cloud() {
        assert_eq!(hello_message("abc"), "camstead-rv-hub:abc");
        assert_eq!(envelope_message("s1", 3, "Ym9keQ"), "camstead-rv:s1:3:Ym9keQ");
    }

    #[test]
    fn dart_signaling_fixture_verifies_and_decodes() {
        let fixture: Value = serde_json::from_str(include_str!("../../../../contracts/fixtures/signaling/session.json")).unwrap();
        let envelope: Envelope = serde_json::from_value(fixture["envelope"].clone()).unwrap();
        let key = URL_SAFE_NO_PAD.decode(fixture["publicKey"].as_str().unwrap()).unwrap();
        let signature = URL_SAFE_NO_PAD.decode(&envelope.signature).unwrap();
        let session = fixture["sessionId"].as_str().unwrap();
        UnparsedPublicKey::new(&ED25519, key)
            .verify(envelope_message(session, envelope.seq, &envelope.body).as_bytes(), &signature)
            .unwrap();
        let body: Body_ = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(&envelope.body).unwrap()).unwrap();
        assert!(matches!(body, Body_::Answer { .. }));
        let request: TunnelRequest = serde_json::from_value(fixture["request"].clone()).unwrap();
        assert_eq!(request.id, 7);
        assert_eq!(request.method, "GET");
        assert_eq!(request.path, "/v1/mode");
        assert!(request.body.is_none());
        let mut response = Vec::new();
        for (part, value) in fixture["responses"].as_array().unwrap().iter().enumerate() {
            assert_eq!(value["id"], request.id);
            assert_eq!(value["part"], part);
            assert_eq!(value["parts"], 2);
            assert_eq!(value["status"], 200);
            assert_eq!(value["contentType"], "application/json");
            response.extend(STANDARD.decode(value["data"].as_str().unwrap()).unwrap());
        }
        assert_eq!(serde_json::from_slice::<Value>(&response).unwrap(), fixture["responseBody"]);
        let update: WsMessage = serde_json::from_value(fixture["update"]["ws"].clone()).unwrap();
        assert_eq!(serde_json::to_value(update).unwrap(), fixture["update"]["ws"]);
    }

    #[test]
    fn dart_presence_fixture_verifies_and_decodes() {
        let fixture: Value = serde_json::from_str(include_str!("../../../../contracts/fixtures/signaling/presence.json")).unwrap();
        let envelope: Envelope = serde_json::from_value(fixture["envelope"].clone()).unwrap();
        let key = URL_SAFE_NO_PAD.decode(fixture["publicKey"].as_str().unwrap()).unwrap();
        let signature = URL_SAFE_NO_PAD.decode(&envelope.signature).unwrap();
        let session = fixture["sessionId"].as_str().unwrap();
        UnparsedPublicKey::new(&ED25519, key)
            .verify(envelope_message(session, envelope.seq, &envelope.body).as_bytes(), &signature)
            .unwrap();
        let raw = URL_SAFE_NO_PAD.decode(&envelope.body).unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&raw).unwrap(), fixture["decodedBody"]);
        let body: Body_ = serde_json::from_slice(&raw).unwrap();
        assert!(matches!(body, Body_::Presence { home: false }));
        let ack: Body_ = serde_json::from_value(fixture["ackBody"].clone()).unwrap();
        assert!(matches!(ack, Body_::Ack {}));
    }

    /// `contracts/fixtures/signaling/pair.json`: the Dart app builds the
    /// same proof and signature, and checks the hub's answer the same way.
    #[test]
    fn dart_pair_fixture_proves_the_code_and_verifies() {
        use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
        use sha2::{Digest, Sha256};
        let fixture: Value = serde_json::from_str(include_str!("../../../../contracts/fixtures/signaling/pair.json")).unwrap();
        let s = |k: &str| fixture[k].as_str().unwrap().to_string();
        let session = s("sessionId");

        // Inputs: keys from their seeds, hashes from the code and token.
        let device = Ed25519KeyPair::from_seed_unchecked(&URL_SAFE_NO_PAD.decode(s("deviceSeed")).unwrap()).unwrap();
        assert_eq!(URL_SAFE_NO_PAD.encode(device.public_key().as_ref()), s("publicKey"));
        let hub = Ed25519KeyPair::from_seed_unchecked(&URL_SAFE_NO_PAD.decode(s("hubSeed")).unwrap()).unwrap();
        assert_eq!(URL_SAFE_NO_PAD.encode(hub.public_key().as_ref()), s("hubPublicKey"));
        assert_eq!(crate::pairing::hash_secret(&s("code")), s("codeHash"));
        assert_eq!(hex::encode(Sha256::digest(s("token").as_bytes())), s("tokenHash"));

        // The proof: HMAC-SHA256 keyed with SHA-256(code).
        let input = pair_message(&session, &s("publicKey"), &s("tokenHash"));
        assert_eq!(input, s("proofInput"));
        let proof = URL_SAFE_NO_PAD.decode(s("proof")).unwrap();
        hmac::verify(&pair_key(&s("codeHash")).unwrap(), input.as_bytes(), &proof).expect("proof");
        let other_code = crate::pairing::hash_secret("another code");
        assert!(hmac::verify(&pair_key(&other_code).unwrap(), input.as_bytes(), &proof).is_err());

        // The envelope, signed with the new key, carries the pair body.
        let envelope: Envelope = serde_json::from_value(fixture["envelope"].clone()).unwrap();
        assert_eq!((envelope.from.as_str(), envelope.seq), (PAIR_FROM, 1));
        UnparsedPublicKey::new(&ED25519, device.public_key().as_ref())
            .verify(
                envelope_message(&session, 1, &envelope.body).as_bytes(),
                &URL_SAFE_NO_PAD.decode(&envelope.signature).unwrap(),
            )
            .expect("signed by the device");
        let raw = URL_SAFE_NO_PAD.decode(&envelope.body).unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&raw).unwrap(), fixture["decodedBody"]);
        match serde_json::from_slice::<Body_>(&raw).unwrap() {
            Body_::Pair {
                public_key,
                device_name,
                platform,
                token_hash,
                proof: p,
                requests,
            } => {
                assert_eq!((public_key, token_hash, p), (s("publicKey"), s("tokenHash"), s("proof")));
                assert_eq!((device_name.as_str(), platform), ("Pixel 9", Platform::Android));
                assert_eq!(requests, None, "an app from before access requests");
            }
            other => panic!("{other:?}"),
        }

        // The hub's answer, signed with its key.
        let reply: Envelope = serde_json::from_value(fixture["reply"].clone()).unwrap();
        UnparsedPublicKey::new(&ED25519, hub.public_key().as_ref())
            .verify(
                envelope_message(&session, reply.seq, &reply.body).as_bytes(),
                &URL_SAFE_NO_PAD.decode(&reply.signature).unwrap(),
            )
            .expect("signed by the hub");
        let body: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(&reply.body).unwrap()).unwrap();
        assert_eq!(body, fixture["replyBody"]);
        let hub_info: camstead_core::api::Hub = serde_json::from_value(body["hub"].clone()).unwrap();
        assert_eq!(hub_info.public_key, s("hubPublicKey"));
        assert_eq!(fixture["errorBody"], json!({ "kind": "error", "code": "pairing_code_invalid" }));
    }

    /// `contracts/fixtures/signaling/ice.json`: the request parses, and the
    /// hub's reply is the `IceConfig` plus `"kind": "ice"`.
    #[test]
    fn ice_fixture_request_and_reply() {
        let fixture: Value = serde_json::from_str(include_str!("../../../../contracts/fixtures/signaling/ice.json")).unwrap();
        let request: Body_ = serde_json::from_value(fixture["request"].clone()).unwrap();
        assert!(matches!(request, Body_::Ice {}));
        let mut config = fixture["reply"].clone();
        config.as_object_mut().unwrap().remove("kind");
        let config: IceConfig = serde_json::from_value(config).unwrap();
        assert_eq!(config.relay.as_ref().unwrap().state, camstead_core::api::RelayState::Ok);
        assert_eq!(ice_reply(&config).unwrap(), fixture["reply"]);
    }

    #[test]
    fn a_presence_report_applies_once() {
        let replay = Replay(Mutex::default());
        let t = chrono::DateTime::parse_from_rfc3339("2026-10-09T03:00:00Z").unwrap().to_utc();
        assert!(replay.first("s1", t));
        assert!(!replay.first("s1", t + chrono::Duration::seconds(30)), "a replay");
        assert!(replay.first("s2", t));
        // Long after the age window the id is forgotten (and the envelope is stale anyway).
        assert!(replay.first("s1", t + chrono::Duration::seconds(10 * MAX_ENVELOPE_AGE_SECS)));
    }

    #[tokio::test]
    async fn remote_body_limit_is_an_error_never_an_empty_success() {
        let (status, ctype, bytes) = collect_response(200, "video/mp4".into(), Body::from(vec![1; 9]), 8).await;
        assert_eq!(status, 502);
        assert_eq!(ctype, "application/json");
        assert_eq!(
            serde_json::from_slice::<Value>(&bytes).unwrap()["error"]["code"],
            "remote_body_unavailable"
        );
        let (status, _, bytes) = collect_response(200, "video/mp4".into(), Body::from(vec![1; 9 << 20]), MAX_RESPONSE_BYTES).await;
        assert_eq!(status, 200);
        assert_eq!(bytes.len(), 9 << 20);
    }
}
