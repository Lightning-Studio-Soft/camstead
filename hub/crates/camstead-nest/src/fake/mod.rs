//! A fake Google for Nest (feature `fake`) for tests, the example and QA,
//! shaped from Google's Device Access documentation and the answers
//! python-google-nest-sdm and Home Assistant were seen to get:
//!
//! - the consent page (`/partnerconnections/{project}/auth`): it checks the
//!   client, the redirect and the scope, and sends the browser straight
//!   back to `https://www.google.com?code=…&scope=…&state=…` (a real one
//!   asks the owner to pick a home and its devices first);
//! - the token endpoint (`/token`, a form): codes once, refresh tokens that
//!   stay the same (Google's don't turn over), access tokens for an hour,
//!   `invalid_client` and `invalid_grant` as Google answers them;
//! - the SDM API (`/sdm/v1/…`): the project's devices, `executeCommand`
//!   for the live stream commands and `GenerateImage`, errors in Google's
//!   `{"error":{code,message,status}}`;
//! - Pub/Sub (`/pubsub/v1/…`): one pull subscription, `:pull` (held up to
//!   a couple of seconds while empty) and `:acknowledge`; messages not
//!   acknowledged come again;
//! - a WebRTC sender per stream ([`sender`]): an answer shaped like
//!   Google's (ICE lite, candidates without a foundation, `sendrecv`, the
//!   old data channel line), then a looped H.264 test pattern (ffmpeg's
//!   testsrc2, the fake Ring cloud's) and a 440 Hz Opus tone;
//! - an RTSPS server ([`rtsps`]) behind its own authority ([`FakeNest::ca_der`]):
//!   the same test pattern and an AAC tone, a stream's token checked, the
//!   connection closed when the stream stops or isn't extended in time.
//!
//! No real token, id or project: everything here is made up.
//!
//! Controls: `POST /_fake/motion/{device}?person=1`, `/_fake/chime/{device}`,
//! `/_fake/sound/{device}`, `/_fake/revoke` (every token stops working),
//! `/_fake/expire` (access tokens only), `/_fake/down` and `/_fake/up`
//! (every answer `503`); `GET /_fake/state`.

pub mod rtsps;
pub mod sender;

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{Form, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::{Notify, oneshot};

/// ffmpeg's testsrc2, 480×270 at 15 fps, a keyframe a second, Constrained
/// Baseline, two seconds (looped): the fake Ring cloud's own file, so the
/// privacy check allows one synthetic clip, not two.
pub const TEST_PATTERN: &[u8] = include_bytes!("../../../camstead-ring/src/fake/testsrc.h264");
/// A 440 Hz tone, AAC-LC, 16 kHz mono, two seconds in ADTS (ffmpeg's
/// `sine`; synthetic), for the RTSP stream's sound.
pub const AAC_TONE: &[u8] = include_bytes!("tone.aac");

/// One of the fake account's devices.
#[derive(Debug, Clone)]
pub struct FakeDevice {
    /// The id after `devices/`.
    pub id: String,
    pub name: String,
    pub room: String,
    /// `sdm.devices.types.DOORBELL` or `CAMERA`.
    pub kind: String,
    pub webrtc: bool,
}

impl FakeDevice {
    /// A battery doorbell: WebRTC, chimes, clip previews, no event images.
    pub fn doorbell(id: &str, room: &str) -> Self {
        Self {
            id: id.into(),
            name: String::new(),
            room: room.into(),
            kind: crate::api::DOORBELL.into(),
            webrtc: true,
        }
    }

    /// An older camera: RTSP, event images, sound events.
    pub fn rtsp_camera(id: &str, name: &str) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            room: "Garage".into(),
            kind: crate::api::CAMERA.into(),
            webrtc: false,
        }
    }

    fn json(&self, project: &str) -> Value {
        let mut traits = json!({
            "sdm.devices.traits.Info": { "customName": self.name },
            "sdm.devices.traits.CameraLiveStream": {
                "maxVideoResolution": { "width": 640, "height": 480 },
                "videoCodecs": ["H264"],
                "audioCodecs": [if self.webrtc { "OPUS" } else { "AAC" }],
                "supportedProtocols": [if self.webrtc { "WEB_RTC" } else { "RTSP" }],
            },
            "sdm.devices.traits.CameraImage": { "maxImageResolution": { "width": 1280, "height": 960 } },
            "sdm.devices.traits.CameraMotion": {},
            "sdm.devices.traits.CameraPerson": {},
        });
        if self.webrtc {
            traits["sdm.devices.traits.CameraClipPreview"] = json!({});
        } else {
            traits["sdm.devices.traits.CameraEventImage"] = json!({});
            traits["sdm.devices.traits.CameraSound"] = json!({});
        }
        if self.kind == crate::api::DOORBELL {
            traits["sdm.devices.traits.DoorbellChime"] = json!({});
        }
        json!({
            "name": format!("enterprises/{project}/devices/{}", self.id),
            "type": self.kind,
            "traits": traits,
            "parentRelations": [{
                "parent": format!("enterprises/{project}/structures/fake-structure/rooms/fake-room"),
                "displayName": self.room,
            }],
        })
    }
}

#[derive(Debug, Clone)]
pub struct Options {
    /// The Device Access project id.
    pub project: String,
    pub client_id: String,
    pub client_secret: String,
    /// The pull subscription's full name.
    pub subscription: String,
    pub devices: Vec<FakeDevice>,
    /// Annex B H.264 to loop.
    pub h264: Vec<u8>,
    pub fps: u32,
    /// Access tokens' lifetime (`expires_in`).
    pub expires_in: u64,
    /// How long a stream lasts unless extended (Google's five minutes).
    pub stream_lifetime: Duration,
    /// How long an empty pull is held.
    pub pull_hold: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            project: "0f1e2d3c-fake-4000-8000-00000000c0de".into(),
            client_id: "100000000001-fakeclient0000000000000000000.apps.googleusercontent.com".into(),
            client_secret: "GOCSPX-fake-nest-secret-00000".into(),
            subscription: "projects/fake-cloud-1/subscriptions/camstead-nest".into(),
            devices: vec![
                FakeDevice::doorbell("fake-doorbell-1", "Front Door"),
                FakeDevice::rtsp_camera("fake-camera-2", "Garage Cam"),
            ],
            h264: TEST_PATTERN.to_vec(),
            fps: 15,
            expires_in: 3599,
            stream_lifetime: Duration::from_secs(300),
            pull_hold: Duration::from_secs(2),
        }
    }
}

/// What the fake saw.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    /// Consent pages opened (each gives a code).
    pub consents: u32,
    /// Codes exchanged for tokens.
    pub exchanges: u32,
    /// Codes refused (used, unknown, or another client's).
    pub refused_codes: u32,
    pub refreshes: u32,
    /// Refresh grants with a token that no longer works.
    pub refused_refreshes: u32,
    /// Requests refused for a bad client id or secret.
    pub bad_clients: u32,
    /// Requests refused for a missing or old access token.
    pub unauthorized: u32,
    pub device_lists: u32,
    /// Every command, by its short name (`GenerateWebRtcStream`…).
    pub commands: HashMap<String, u32>,
    /// Streams started (either kind).
    pub streams: u32,
    /// Streams running now.
    pub streams_now: u32,
    /// Streams stopped by the hub.
    pub stopped: u32,
    /// Streams ended because nobody extended them in time.
    pub expired: u32,
    pub extended: u32,
    /// WebRTC offers refused (media out of order, audio not receive only).
    pub refused_offers: u32,
    /// RTSPS connections that played, and those refused (a bad token).
    pub rtsps_plays: u32,
    pub rtsps_refused: u32,
    pub frames_sent: u64,
    pub pulls: u32,
    pub acks: u32,
    /// Messages waiting to be acknowledged.
    pub queued: u32,
    pub images: u32,
    /// Event pictures refused (expired, or a bad token).
    pub images_refused: u32,
}

pub(crate) struct Stream {
    pub device: String,
    pub webrtc: bool,
    /// The RTSP stream's `auth` token (in its link).
    pub token: String,
    pub expires: Instant,
    /// Ends the sender or the RTSPS connection.
    pub stop: Option<oneshot::Sender<()>>,
}

pub(crate) struct Shared {
    pub opts: Options,
    pub stats: Mutex<Stats>,
    /// Codes not yet exchanged, and the redirect each was given for.
    codes: Mutex<HashMap<String, String>>,
    refresh_tokens: Mutex<HashSet<String>>,
    access_tokens: Mutex<HashSet<String>>,
    /// Running streams by handle (extension token or media session id).
    pub streams: Mutex<HashMap<String, Stream>>,
    /// Pub/Sub messages: ack id → (the message, when last handed out).
    queue: Mutex<Vec<(String, Value, Option<Instant>)>>,
    queued: Notify,
    /// Event pictures: id → (token, made at).
    images: Mutex<HashMap<String, (String, Instant)>>,
    /// Event ids `GenerateImage` takes, by device: (event id, when).
    events: Mutex<Vec<(String, String, Instant)>>,
    down: AtomicBool,
    counter: Mutex<u64>,
    pub aus: Vec<(Vec<u8>, bool)>,
    pub rtsps_port: Mutex<u16>,
    pub base: Mutex<String>,
}

impl Shared {
    pub(crate) fn next(&self) -> u64 {
        let mut c = self.counter.lock().unwrap();
        *c += 1;
        *c
    }

    fn token(&self, prefix: &str) -> String {
        format!("{prefix}-{}-{}", self.next(), hex::encode(rand::random::<[u8; 8]>()))
    }

    pub(crate) fn stat(&self, f: impl FnOnce(&mut Stats)) {
        f(&mut self.stats.lock().unwrap());
    }

    fn device(&self, id: &str) -> Option<&FakeDevice> {
        self.opts.devices.iter().find(|d| d.id == id)
    }
}

/// A running fake Google; stops when dropped.
pub struct FakeNest {
    addr: SocketAddr,
    shared: Arc<Shared>,
    tls: rtsps::Tls,
    tasks: Vec<tokio::task::JoinHandle<()>>,
}

impl Drop for FakeNest {
    fn drop(&mut self) {
        for t in &self.tasks {
            t.abort();
        }
        for (_, s) in self.shared.streams.lock().unwrap().drain() {
            if let Some(stop) = s.stop {
                let _ = stop.send(());
            }
        }
    }
}

impl FakeNest {
    pub async fn start(opts: Options) -> Self {
        Self::start_on(opts, 0, 0).await
    }

    /// On `port` (HTTP) and `rtsps_port` (0: any).
    pub async fn start_on(opts: Options, port: u16, rtsps_port: u16) -> Self {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", port))
            .await
            .expect("a port for the fake Google");
        let addr = listener.local_addr().unwrap();
        let aus = access_units(&opts.h264);
        let shared = Arc::new(Shared {
            opts,
            stats: Mutex::new(Stats::default()),
            codes: Mutex::new(HashMap::new()),
            refresh_tokens: Mutex::new(HashSet::new()),
            access_tokens: Mutex::new(HashSet::new()),
            streams: Mutex::new(HashMap::new()),
            queue: Mutex::new(Vec::new()),
            queued: Notify::new(),
            images: Mutex::new(HashMap::new()),
            events: Mutex::new(Vec::new()),
            down: AtomicBool::new(false),
            counter: Mutex::new(0),
            aus,
            rtsps_port: Mutex::new(0),
            base: Mutex::new(format!("http://{addr}/")),
        });
        let tls = rtsps::Tls::new();
        let rtsps_listener = tokio::net::TcpListener::bind(("127.0.0.1", rtsps_port))
            .await
            .expect("a port for the fake RTSPS server");
        *shared.rtsps_port.lock().unwrap() = rtsps_listener.local_addr().unwrap().port();
        let app = Router::new()
            .route("/partnerconnections/{project}/auth", get(consent))
            .route("/token", post(token))
            .route("/sdm/v1/enterprises/{project}/devices", get(devices))
            .route("/sdm/v1/enterprises/{project}/devices/{call}", post(execute))
            .route("/pubsub/v1/projects/{project}/subscriptions/{call}", post(pubsub))
            .route("/_image/{id}", get(image))
            .route("/_fake/motion/{device}", post(fake_motion))
            .route("/_fake/chime/{device}", post(fake_chime))
            .route("/_fake/sound/{device}", post(fake_sound))
            .route("/_fake/revoke", post(fake_revoke))
            .route("/_fake/expire", post(fake_expire))
            .route("/_fake/down", post(fake_down))
            .route("/_fake/up", post(fake_up))
            .route("/_fake/state", get(fake_state))
            .with_state(Arc::clone(&shared));
        let http = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let rtsps_task = tokio::spawn(rtsps::serve(rtsps_listener, tls.acceptor(), Arc::clone(&shared)));
        let reaper = tokio::spawn(reap(Arc::clone(&shared)));
        Self {
            addr,
            shared,
            tls,
            tasks: vec![http, rtsps_task, reaper],
        }
    }

    /// `http://127.0.0.1:<port>/`, for `Endpoints::at`.
    pub fn url(&self) -> url::Url {
        url::Url::parse(&format!("http://{}/", self.addr)).unwrap()
    }

    pub fn port(&self) -> u16 {
        self.addr.port()
    }

    pub fn rtsps_port(&self) -> u16 {
        *self.shared.rtsps_port.lock().unwrap()
    }

    /// The fake's own authority (DER): its RTSPS server's certificate is
    /// signed by it, for `127.0.0.1` and `localhost`.
    pub fn ca_der(&self) -> Vec<u8> {
        self.tls.ca_der()
    }

    pub fn options(&self) -> &Options {
        &self.shared.opts
    }

    pub fn stats(&self) -> Stats {
        self.shared.stats.lock().unwrap().clone()
    }

    /// `enterprises/{project}/devices/{id}`.
    pub fn device_name(&self, id: &str) -> String {
        format!("enterprises/{}/devices/{id}", self.shared.opts.project)
    }

    /// Motion (and a person) on `device`, an event thread's start.
    pub fn motion(&self, device: &str, person: bool) {
        publish_event(&self.shared, device, &["Motion"], person);
    }

    pub fn chime(&self, device: &str) {
        publish_event(&self.shared, device, &["Chime"], false);
    }

    /// Every token stops working (access removed in the Partner Connections
    /// Manager).
    pub fn revoke(&self) {
        self.shared.refresh_tokens.lock().unwrap().clear();
        self.shared.access_tokens.lock().unwrap().clear();
    }

    /// Access tokens stop working (the client refreshes).
    pub fn expire(&self) {
        self.shared.access_tokens.lock().unwrap().clear();
    }

    /// Every answer `503` while down.
    pub fn set_down(&self, down: bool) {
        self.shared.down.store(down, Ordering::SeqCst);
    }

    /// Refresh tokens that work now.
    pub fn refresh_tokens(&self) -> Vec<String> {
        self.shared.refresh_tokens.lock().unwrap().iter().cloned().collect()
    }

    /// The address the consent page sends the browser to, as a browser
    /// would follow it (what the owner pastes).
    pub async fn consent(&self, consent_url: &str) -> Result<String, String> {
        let r = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap()
            .get(consent_url)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        r.headers()
            .get("location")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
            .ok_or_else(|| format!("no redirect ({})", r.status()))
    }
}

/// Ends streams nobody extended in time, and forgets old event pictures.
async fn reap(s: Arc<Shared>) {
    loop {
        tokio::time::sleep(Duration::from_millis(250)).await;
        let now = Instant::now();
        let mut gone = Vec::new();
        {
            let mut streams = s.streams.lock().unwrap();
            streams.retain(|_, st| {
                if st.expires <= now {
                    gone.push(st.stop.take());
                    false
                } else {
                    true
                }
            });
        }
        for stop in gone {
            if let Some(stop) = stop {
                let _ = stop.send(());
            }
            s.stat(|st| {
                st.expired += 1;
                st.streams_now = st.streams_now.saturating_sub(1);
            });
        }
        s.images.lock().unwrap().retain(|_, (_, at)| at.elapsed() < Duration::from_secs(60));
    }
}

fn error(code: StatusCode, status: &str, message: &str) -> Response {
    (
        code,
        Json(json!({ "error": { "code": code.as_u16(), "message": message, "status": status } })),
    )
        .into_response()
}

fn down(s: &Shared) -> Option<Response> {
    s.down.load(Ordering::SeqCst).then(|| {
        error(
            StatusCode::SERVICE_UNAVAILABLE,
            "UNAVAILABLE",
            "The service is currently unavailable.",
        )
    })
}

fn authorized(s: &Shared, headers: &HeaderMap) -> Option<Response> {
    let ok = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .is_some_and(|t| s.access_tokens.lock().unwrap().contains(t));
    if ok {
        return None;
    }
    s.stat(|st| st.unauthorized += 1);
    Some(error(
        StatusCode::UNAUTHORIZED,
        "UNAUTHENTICATED",
        "Request had invalid authentication credentials.",
    ))
}

#[derive(Deserialize)]
struct ConsentQuery {
    #[serde(default)]
    redirect_uri: String,
    #[serde(default)]
    client_id: String,
    #[serde(default)]
    response_type: String,
    #[serde(default)]
    scope: String,
    #[serde(default)]
    access_type: String,
    #[serde(default)]
    state: Option<String>,
}

/// The Partner Connections Manager: the owner allows the project at once.
async fn consent(State(s): State<Arc<Shared>>, Path(project): Path<String>, Query(q): Query<ConsentQuery>) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    if project != s.opts.project || q.client_id != s.opts.client_id {
        return (StatusCode::BAD_REQUEST, "Error 400: invalid_request (unknown project or client)").into_response();
    }
    if q.redirect_uri != crate::auth::REDIRECT
        || q.response_type != "code"
        || q.access_type != "offline"
        || !q.scope.split(' ').any(|sc| sc == "https://www.googleapis.com/auth/sdm.service")
    {
        return (StatusCode::BAD_REQUEST, "Error 400: redirect_uri_mismatch or a bad request").into_response();
    }
    let code = format!("4/0Afake{}", s.token("code"));
    s.codes.lock().unwrap().insert(code.clone(), q.redirect_uri.clone());
    s.stat(|st| st.consents += 1);
    let mut back = url::Url::parse(&q.redirect_uri).unwrap();
    {
        let mut pairs = back.query_pairs_mut();
        if let Some(state) = &q.state {
            pairs.append_pair("state", state);
        }
        pairs.append_pair("code", &code).append_pair("scope", &q.scope);
    }
    (StatusCode::FOUND, [("location", back.to_string())]).into_response()
}

#[derive(Deserialize)]
struct Grant {
    grant_type: String,
    #[serde(default)]
    code: String,
    #[serde(default)]
    redirect_uri: String,
    #[serde(default)]
    refresh_token: String,
    #[serde(default)]
    client_id: String,
    #[serde(default)]
    client_secret: String,
}

async fn token(State(s): State<Arc<Shared>>, Form(g): Form<Grant>) -> Response {
    if let Some(r) = down(&s) {
        return r;
    }
    if g.client_id != s.opts.client_id || g.client_secret != s.opts.client_secret {
        s.stat(|st| st.bad_clients += 1);
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error": "invalid_client", "error_description": "Unauthorized"})),
        )
            .into_response();
    }
    let access = |s: &Shared| {
        let at = format!("ya29.fake-{}", s.token("at"));
        s.access_tokens.lock().unwrap().insert(at.clone());
        at
    };
    match g.grant_type.as_str() {
        "authorization_code" => {
            let ok = s.codes.lock().unwrap().remove(&g.code).is_some_and(|r| r == g.redirect_uri);
            if !ok {
                s.stat(|st| st.refused_codes += 1);
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({"error": "invalid_grant", "error_description": "Bad Request"})),
                )
                    .into_response();
            }
            let rt = format!("1//0fake-{}", s.token("rt"));
            s.refresh_tokens.lock().unwrap().insert(rt.clone());
            s.stat(|st| st.exchanges += 1);
            Json(json!({
                "access_token": access(&s), "expires_in": s.opts.expires_in, "refresh_token": rt,
                "scope": "https://www.googleapis.com/auth/sdm.service https://www.googleapis.com/auth/pubsub",
                "token_type": "Bearer"
            }))
            .into_response()
        }
        "refresh_token" => {
            if !s.refresh_tokens.lock().unwrap().contains(&g.refresh_token) {
                s.stat(|st| st.refused_refreshes += 1);
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({"error": "invalid_grant", "error_description": "Token has been expired or revoked."})),
                )
                    .into_response();
            }
            s.stat(|st| st.refreshes += 1);
            // Google's refresh tokens don't turn over: none in the answer.
            Json(json!({
                "access_token": access(&s), "expires_in": s.opts.expires_in,
                "scope": "https://www.googleapis.com/auth/sdm.service https://www.googleapis.com/auth/pubsub",
                "token_type": "Bearer"
            }))
            .into_response()
        }
        _ => (StatusCode::BAD_REQUEST, Json(json!({"error": "unsupported_grant_type"}))).into_response(),
    }
}

async fn devices(State(s): State<Arc<Shared>>, headers: HeaderMap, Path(project): Path<String>) -> Response {
    if let Some(r) = down(&s).or_else(|| authorized(&s, &headers)) {
        return r;
    }
    if project != s.opts.project {
        return error(StatusCode::NOT_FOUND, "NOT_FOUND", "Enterprise not found.");
    }
    s.stat(|st| st.device_lists += 1);
    let list: Vec<Value> = s.opts.devices.iter().map(|d| d.json(&s.opts.project)).collect();
    Json(json!({ "devices": list })).into_response()
}

#[derive(Deserialize)]
struct Command {
    #[serde(default)]
    command: String,
    #[serde(default)]
    params: Value,
}

fn expires_at(s: &Shared) -> String {
    let lifetime = chrono::Duration::from_std(s.opts.stream_lifetime).unwrap_or_default();
    (chrono::Utc::now() + lifetime).to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

async fn execute(
    State(s): State<Arc<Shared>>,
    headers: HeaderMap,
    Path((project, call)): Path<(String, String)>,
    Json(c): Json<Command>,
) -> Response {
    if let Some(r) = down(&s).or_else(|| authorized(&s, &headers)) {
        return r;
    }
    let Some(id) = call.strip_suffix(":executeCommand") else {
        return error(StatusCode::NOT_FOUND, "NOT_FOUND", "Method not found.");
    };
    let Some(device) = s.device(id).cloned().filter(|_| project == s.opts.project) else {
        return error(StatusCode::NOT_FOUND, "NOT_FOUND", "Device not found.");
    };
    let short = c.command.rsplit('.').next().unwrap_or_default().to_string();
    s.stat(|st| *st.commands.entry(short.clone()).or_default() += 1);
    let wrong = || {
        error(
            StatusCode::BAD_REQUEST,
            "INVALID_ARGUMENT",
            "Command not supported for this device's streaming protocol.",
        )
    };
    match short.as_str() {
        "GenerateWebRtcStream" => {
            if !device.webrtc {
                return wrong();
            }
            let Some(offer) = c.params["offerSdp"].as_str() else {
                return error(
                    StatusCode::BAD_REQUEST,
                    "INVALID_ARGUMENT",
                    "offerSdp value must be set. This is a required field.",
                );
            };
            let answer = match sender::start(Arc::clone(&s), offer).await {
                Ok(a) => a,
                Err((code, status, message)) => {
                    s.stat(|st| st.refused_offers += 1);
                    return error(code, status, &message);
                }
            };
            let session = format!("fake-media-session-{}", s.next());
            s.streams.lock().unwrap().insert(
                session.clone(),
                Stream {
                    device: device.id.clone(),
                    webrtc: true,
                    token: String::new(),
                    expires: Instant::now() + s.opts.stream_lifetime,
                    stop: Some(answer.stop),
                },
            );
            s.stat(|st| {
                st.streams += 1;
                st.streams_now += 1;
            });
            Json(json!({ "results": { "answerSdp": answer.sdp, "expiresAt": expires_at(&s), "mediaSessionId": session } })).into_response()
        }
        "GenerateRtspStream" => {
            if device.webrtc {
                return wrong();
            }
            let handle = format!("fake-extension-{}", s.token("ext"));
            let token = format!("g.0.fake-{}", s.token("stream"));
            let port = *s.rtsps_port.lock().unwrap();
            let url = format!("rtsps://127.0.0.1:{port}/sdm_live_stream/{}?auth={token}", device.id);
            s.streams.lock().unwrap().insert(
                handle.clone(),
                Stream {
                    device: device.id.clone(),
                    webrtc: false,
                    token: token.clone(),
                    expires: Instant::now() + s.opts.stream_lifetime,
                    stop: None,
                },
            );
            s.stat(|st| {
                st.streams += 1;
                st.streams_now += 1;
            });
            Json(json!({ "results": {
                "streamUrls": { "rtspUrl": url },
                "streamExtensionToken": handle, "streamToken": token, "expiresAt": expires_at(&s)
            } }))
            .into_response()
        }
        "ExtendWebRtcStream" | "ExtendRtspStream" => {
            let key = if short == "ExtendWebRtcStream" {
                "mediaSessionId"
            } else {
                "streamExtensionToken"
            };
            let handle = c.params[key].as_str().unwrap_or_default().to_string();
            let mut streams = s.streams.lock().unwrap();
            let Some(mut st) = streams.remove(&handle).filter(|st| st.device == device.id) else {
                return error(StatusCode::BAD_REQUEST, "FAILED_PRECONDITION", "Stream not found or expired.");
            };
            st.expires = Instant::now() + s.opts.stream_lifetime;
            // An RTSP stream's extension token changes; a session id stays.
            let next = if st.webrtc {
                handle
            } else {
                format!("fake-extension-{}", s.token("ext"))
            };
            let token = st.token.clone();
            let webrtc = st.webrtc;
            streams.insert(next.clone(), st);
            drop(streams);
            s.stat(|st| st.extended += 1);
            let results = if webrtc {
                json!({ "expiresAt": expires_at(&s), "mediaSessionId": next })
            } else {
                json!({ "streamExtensionToken": next, "streamToken": token, "expiresAt": expires_at(&s) })
            };
            Json(json!({ "results": results })).into_response()
        }
        "StopWebRtcStream" | "StopRtspStream" => {
            let key = if short == "StopWebRtcStream" {
                "mediaSessionId"
            } else {
                "streamExtensionToken"
            };
            let handle = c.params[key].as_str().unwrap_or_default();
            let st = s.streams.lock().unwrap().remove(handle);
            if let Some(mut st) = st {
                if let Some(stop) = st.stop.take() {
                    let _ = stop.send(());
                }
                s.stat(|x| {
                    x.stopped += 1;
                    x.streams_now = x.streams_now.saturating_sub(1);
                });
            }
            Json(json!({ "results": {} })).into_response()
        }
        "GenerateImage" => {
            let event = c.params["eventId"].as_str().unwrap_or_default();
            let ok = s
                .events
                .lock()
                .unwrap()
                .iter()
                .any(|(d, e, at)| *d == device.id && e == event && at.elapsed() < Duration::from_secs(30));
            if device.webrtc || !ok {
                return error(
                    StatusCode::BAD_REQUEST,
                    "FAILED_PRECONDITION",
                    "Event ID is not valid for this device or it expired.",
                );
            }
            let id = format!("img-{}", s.next());
            let token = format!("g.0.fake-image-{}", s.token("img"));
            s.images.lock().unwrap().insert(id.clone(), (token.clone(), Instant::now()));
            let base = s.base.lock().unwrap().clone();
            Json(json!({ "results": { "url": format!("{base}_image/{id}"), "token": token } })).into_response()
        }
        _ => error(StatusCode::BAD_REQUEST, "INVALID_ARGUMENT", "Command not supported."),
    }
}

/// An event's picture: the token as `Basic`, within 30 s.
async fn image(State(s): State<Arc<Shared>>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    let given = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Basic "))
        .unwrap_or_default()
        .to_string();
    let ok = s
        .images
        .lock()
        .unwrap()
        .get(&id)
        .is_some_and(|(t, at)| *t == given && at.elapsed() < Duration::from_secs(30));
    if !ok {
        s.stat(|st| st.images_refused += 1);
        return error(StatusCode::GATEWAY_TIMEOUT, "DEADLINE_EXCEEDED", "The image expired.");
    }
    s.stat(|st| st.images += 1);
    ([("content-type", "image/jpeg")], test_jpeg()).into_response()
}

/// A small JPEG (markers only; nothing decodes it).
pub fn test_jpeg() -> Vec<u8> {
    let mut v = vec![
        0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0, 1, 1, 0, 0, 1, 0, 1, 0, 0,
    ];
    v.extend_from_slice(&[0xff, 0xfe, 0x00, 0x0b]);
    v.extend_from_slice(b"fake nest");
    v.extend_from_slice(&[0xff, 0xd9]);
    v
}

/// One SDM event message for `device`, queued on the subscription. Motion
/// and a person come as an event thread (STARTED); a chime too.
fn publish_event(s: &Shared, device: &str, kinds: &[&str], person: bool) {
    let Some(d) = s.device(device).cloned() else { return };
    let session = format!("CjY5fake-session-{}", s.next());
    let mut events = serde_json::Map::new();
    let mut add = |trait_name: &str, kind: &str| {
        let id = format!("fake-event-{}", s.next());
        s.events.lock().unwrap().push((d.id.clone(), id.clone(), Instant::now()));
        let mut body = json!({ "eventSessionId": session, "eventId": id });
        if d.webrtc {
            // Doorbells link events to clips by session, no image id.
            body = json!({ "eventSessionId": session });
        }
        events.insert(format!("sdm.devices.events.{trait_name}.{kind}"), body);
    };
    for k in kinds {
        match *k {
            "Motion" => add("CameraMotion", "Motion"),
            "Chime" => add("DoorbellChime", "Chime"),
            "Sound" => add("CameraSound", "Sound"),
            _ => {}
        }
    }
    if person {
        add("CameraPerson", "Person");
    }
    if d.webrtc {
        events.insert(
            "sdm.devices.events.CameraClipPreview.ClipPreview".into(),
            json!({ "eventSessionId": session, "previewUrl": format!("{}_clip/{session}", s.base.lock().unwrap()) }),
        );
    }
    let name = format!("enterprises/{}/devices/{}", s.opts.project, d.id);
    let mut message = json!({
        "eventId": uuid(s),
        "timestamp": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        "resourceUpdate": { "name": name, "events": events },
        "userId": "AVPHwEfakeUser",
        "resourceGroup": [name],
    });
    if d.webrtc || kinds.contains(&"Chime") || person || kinds.contains(&"Motion") {
        message["eventThreadId"] = json!(uuid(s));
        message["eventThreadState"] = json!("STARTED");
    }
    queue(s, message);
}

fn uuid(s: &Shared) -> String {
    let n = s.next();
    format!("{:08x}-fake-4000-8000-{:012x}", n, rand::random::<u32>())
}

fn queue(s: &Shared, message: Value) {
    let ack = format!("fake-ack-{}", s.next());
    s.queue.lock().unwrap().push((ack, message, None));
    s.stat(|st| st.queued += 1);
    s.queued.notify_waiters();
}

/// How long a handed-out message waits for its acknowledgement before it's
/// handed out again (Pub/Sub's default ack deadline).
const ACK_DEADLINE: Duration = Duration::from_secs(10);

async fn pubsub(
    State(s): State<Arc<Shared>>,
    headers: HeaderMap,
    Path((project, call)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> Response {
    if let Some(r) = down(&s).or_else(|| authorized(&s, &headers)) {
        return r;
    }
    let (name, method) = call.split_once(':').unwrap_or((call.as_str(), ""));
    if format!("projects/{project}/subscriptions/{name}") != s.opts.subscription {
        return error(StatusCode::NOT_FOUND, "NOT_FOUND", "Resource not found (resource=camstead-nest).");
    }
    match method {
        "pull" => {
            s.stat(|st| st.pulls += 1);
            let max = body["maxMessages"].as_u64().unwrap_or(10).max(1) as usize;
            let deadline = tokio::time::Instant::now() + s.opts.pull_hold;
            loop {
                let waiting = s.queued.notified();
                let out: Vec<Value> = {
                    let mut q = s.queue.lock().unwrap();
                    q.iter_mut()
                        .filter(|(_, _, at)| at.is_none_or(|t| t.elapsed() > ACK_DEADLINE))
                        .take(max)
                        .map(|(ack, m, at)| {
                            *at = Some(Instant::now());
                            json!({
                                "ackId": ack,
                                "message": {
                                    "data": B64.encode(serde_json::to_vec(m).unwrap()),
                                    "messageId": format!("{}", rand::random::<u32>()),
                                    "publishTime": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
                                }
                            })
                        })
                        .collect()
                };
                if !out.is_empty() {
                    return Json(json!({ "receivedMessages": out })).into_response();
                }
                if tokio::time::timeout_at(deadline, waiting).await.is_err() {
                    return Json(json!({})).into_response();
                }
            }
        }
        "acknowledge" => {
            let ids: HashSet<String> = body["ackIds"]
                .as_array()
                .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
                .unwrap_or_default();
            let mut q = s.queue.lock().unwrap();
            let before = q.len();
            q.retain(|(ack, _, _)| !ids.contains(ack));
            let acked = (before - q.len()) as u32;
            let left = q.len() as u32;
            drop(q);
            s.stat(|st| {
                st.acks += acked;
                st.queued = left;
            });
            Json(json!({})).into_response()
        }
        _ => error(StatusCode::NOT_FOUND, "NOT_FOUND", "Method not found."),
    }
}

#[derive(Deserialize)]
struct MotionQuery {
    #[serde(default)]
    person: Option<u8>,
}

async fn fake_motion(State(s): State<Arc<Shared>>, Path(device): Path<String>, Query(q): Query<MotionQuery>) -> StatusCode {
    publish_event(&s, &device, &["Motion"], q.person == Some(1));
    StatusCode::NO_CONTENT
}

async fn fake_chime(State(s): State<Arc<Shared>>, Path(device): Path<String>) -> StatusCode {
    publish_event(&s, &device, &["Chime"], false);
    StatusCode::NO_CONTENT
}

async fn fake_sound(State(s): State<Arc<Shared>>, Path(device): Path<String>) -> StatusCode {
    publish_event(&s, &device, &["Sound"], false);
    StatusCode::NO_CONTENT
}

async fn fake_revoke(State(s): State<Arc<Shared>>) -> StatusCode {
    s.refresh_tokens.lock().unwrap().clear();
    s.access_tokens.lock().unwrap().clear();
    StatusCode::NO_CONTENT
}

async fn fake_expire(State(s): State<Arc<Shared>>) -> StatusCode {
    s.access_tokens.lock().unwrap().clear();
    StatusCode::NO_CONTENT
}

async fn fake_down(State(s): State<Arc<Shared>>) -> StatusCode {
    s.down.store(true, Ordering::SeqCst);
    StatusCode::NO_CONTENT
}

async fn fake_up(State(s): State<Arc<Shared>>) -> StatusCode {
    s.down.store(false, Ordering::SeqCst);
    StatusCode::NO_CONTENT
}

async fn fake_state(State(s): State<Arc<Shared>>) -> Json<Stats> {
    Json(s.stats.lock().unwrap().clone())
}

/// The NAL units of an Annex B stream (start codes removed).
pub fn nal_units(h264: &[u8]) -> impl Iterator<Item = &[u8]> {
    crate::live::nal_units(h264)
}

/// The access units of an Annex B stream: parameter sets and SEI go with
/// the picture after them. `(bytes, keyframe)`.
pub fn access_units(h264: &[u8]) -> Vec<(Vec<u8>, bool)> {
    let mut out = Vec::new();
    let mut cur: Vec<u8> = Vec::new();
    let mut key = false;
    for nal in nal_units(h264) {
        let kind = nal.first().map(|b| b & 0x1f).unwrap_or(0);
        cur.extend_from_slice(&[0, 0, 0, 1]);
        cur.extend_from_slice(nal);
        if kind == 5 {
            key = true;
        }
        if kind == 1 || kind == 5 {
            out.push((std::mem::take(&mut cur), key));
            key = false;
        }
    }
    out
}

/// The strongest of `candidates` (Hz) in `pcm` at `rate`, and its share of
/// the signal's power (Goertzel): how tests tell a tone came through.
pub fn strongest_tone(pcm: &[i16], rate: u32, candidates: impl IntoIterator<Item = f64>) -> Option<(f64, f64)> {
    let n = pcm.len() as f64;
    if pcm.is_empty() {
        return None;
    }
    let total: f64 = pcm.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / n;
    if total <= 0.0 {
        return None;
    }
    candidates
        .into_iter()
        .map(|f| {
            let w = 2.0 * std::f64::consts::PI * f / f64::from(rate);
            let (mut s1, mut s2) = (0.0f64, 0.0f64);
            for x in pcm {
                let s0 = f64::from(*x) + 2.0 * w.cos() * s1 - s2;
                s2 = s1;
                s1 = s0;
            }
            let power = (s1 * s1 + s2 * s2 - 2.0 * w.cos() * s1 * s2) * 2.0 / (n * n);
            (f, power / total)
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_test_pattern_is_whole_pictures_with_keyframes() {
        let aus = access_units(TEST_PATTERN);
        assert_eq!(aus.len(), 30, "two seconds at 15 fps");
        assert!(aus[0].1 && aus[15].1 && !aus[1].1);
    }

    #[test]
    fn the_aac_tone_is_adts_lc_at_16k() {
        let frames = rtsps::adts_frames(AAC_TONE);
        assert!(frames.len() > 25, "{}", frames.len());
        let (format, _) = camstead_cloudkeys::AudioFormat::from_adts(AAC_TONE).unwrap();
        assert_eq!((format.sample_rate, format.channels), (16_000, 1));
    }
}
