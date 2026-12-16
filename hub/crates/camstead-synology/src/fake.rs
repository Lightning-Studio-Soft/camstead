//! A fake Synology Surveillance Station (feature `fake`) for tests, the
//! example and QA, shaped from Synology's Web API documents (v3.11) and
//! py-synologydsm-api (MIT):
//!
//! - `/webapi/query.cgi` (`SYNO.API.Info`, no login);
//! - `/webapi/entry.cgi`: `SYNO.API.Auth` `login` (GET or POST, `sid`;
//!   400 for a wrong password, counted; DSM's auto block after ten: 407)
//!   and `logout`; `SYNO.SurveillanceStation.Camera` `List`,
//!   `GetLiveViewPath` (an RTSP link naming the NAS's other address, with
//!   the account and a stream key: a new one each time, valid for a while,
//!   or a fixed one for tests) and `GetSnapshot`;
//!   `SYNO.SurveillanceStation.Recording` `List` (the motion recordings the
//!   controls make); 119 for a session that ended.
//!
//! It has no RTSP of its own: the tests use `camstead_rtsps`' fake camera
//! with the fixed key as its password, and the QA script mediamtx, whose
//! logins it checks (`POST /_fake/rtsp-auth`, mediamtx's HTTP auth).
//!
//! Controls (no login): `POST /_fake/motion/{camera}/{on|off}`, `POST
//! /_fake/expire` (every session ends), `GET /_fake/state`.

use std::collections::{BTreeMap, HashMap};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, RawQuery, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use serde::Serialize;
use serde_json::{Value, json};

/// A JPEG's markers only (nothing decodes it).
pub const JPEG: &[u8] = &[
    0xff, 0xd8, 0xff, 0xe0, 0, 16, b'J', b'F', b'I', b'F', 0, 1, 1, 0, 0, 1, 0, 1, 0, 0, 0xff, 0xd9,
];

#[derive(Debug, Clone)]
pub struct FakeCam {
    pub id: i64,
    pub name: String,
    pub vendor: String,
    pub model: String,
    pub status: i64,
    pub video_codec: i64,
    pub audio_codec: i64,
    pub resolution: String,
}

impl FakeCam {
    pub fn new(id: i64, name: &str, vendor: &str, model: &str) -> Self {
        Self {
            id,
            name: name.into(),
            vendor: vendor.into(),
            model: model.into(),
            status: 1,
            video_codec: 3,
            audio_codec: 4,
            resolution: "896x512".into(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Options {
    pub account: String,
    pub password: String,
    pub cameras: Vec<FakeCam>,
    /// The address the live view paths name (the NAS's other network).
    pub rtsp_host: String,
    pub rtsp_port: u16,
    /// Always this stream key (tests); `None`: a new one each time.
    pub fixed_key: Option<String>,
    /// The live view path's form, `{id}` the camera's: Surveillance
    /// Station's `Sms={id}.unicast`; mediamtx takes no `=` in a path, so
    /// the QA script asks for `Sms_{id}.unicast`.
    pub path_form: String,
    pub key_ttl: Duration,
    pub tls: bool,
    /// Failed logins before DSM's auto block.
    pub lock_after: u32,
}

impl Default for Options {
    /// A Hikvision camera, a Reolink one, and a disabled one.
    fn default() -> Self {
        let mut shed = FakeCam::new(9, "Old shed", "Foscam", "FI9805W");
        shed.status = 7;
        Self {
            account: "camstead".into(),
            password: "fake-dsm-password-0001".into(),
            cameras: vec![
                FakeCam::new(1, "Driveway", "Hikvision", "DS-2CD2143G2-I"),
                FakeCam::new(4, "Garden", "Reolink", "RLC-810A"),
                shed,
            ],
            rtsp_host: "192.0.2.10".into(),
            rtsp_port: 554,
            fixed_key: None,
            path_form: "Sms={id}.unicast".into(),
            key_ttl: Duration::from_secs(3600),
            tls: false,
            lock_after: 10,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    pub refused: u32,
    pub logins: u32,
    pub blocked: bool,
    pub live_paths: u32,
    pub snapshots: u32,
    pub recording_lists: u32,
    pub expired_answers: u32,
    pub rtsp_ok: u32,
    pub rtsp_refused: u32,
    pub calls: BTreeMap<String, u32>,
}

#[derive(Debug, Clone)]
struct Rec {
    id: i64,
    camera: i64,
    reason: i64,
    start: i64,
    recording: bool,
}

struct Inner {
    opts: Options,
    stats: Stats,
    sids: Vec<String>,
    keys: HashMap<String, Instant>,
    recs: Vec<Rec>,
    n: i64,
}

pub struct Shared {
    inner: Mutex<Inner>,
}

pub struct FakeSynology {
    pub addr: SocketAddr,
    pub fingerprint: Option<String>,
    shared: Arc<Shared>,
}

impl FakeSynology {
    pub async fn start(opts: Options) -> Self {
        Self::start_on("127.0.0.1:0".parse().expect("an address"), opts).await
    }

    pub async fn start_on(bind: SocketAddr, opts: Options) -> Self {
        let tls = opts.tls;
        let shared = Arc::new(Shared {
            inner: Mutex::new(Inner {
                opts,
                stats: Stats::default(),
                sids: Vec::new(),
                keys: HashMap::new(),
                recs: Vec::new(),
                n: 0,
            }),
        });
        let app = Router::new()
            .route("/webapi/query.cgi", get(query))
            .route("/webapi/entry.cgi", any(entry))
            .route("/webapi/auth.cgi", any(entry))
            .route("/_fake/motion/{camera}/{on}", post(motion))
            .route("/_fake/expire", post(expire))
            .route("/_fake/rtsp-auth", post(rtsp_auth))
            .route("/_fake/state", get(state))
            .with_state(Arc::clone(&shared));
        let (addr, fingerprint) = camstead_bridge::testing::serve(app, bind, tls).await;
        Self { addr, fingerprint, shared }
    }

    pub fn host(&self) -> String {
        format!("127.0.0.1:{}", self.addr.port())
    }

    pub fn stats(&self) -> Stats {
        self.shared.inner.lock().expect("poisoned").stats.clone()
    }

    pub fn motion(&self, camera: i64, on: bool) {
        set_motion(&self.shared, camera, on);
    }

    pub fn expire_sessions(&self) {
        self.shared.inner.lock().expect("poisoned").sids.clear();
    }
}

fn set_motion(s: &Shared, camera: i64, on: bool) {
    let mut inner = s.inner.lock().expect("poisoned");
    if on {
        inner.n += 1;
        let id = 1000 + inner.n;
        let start = 1_792_700_000 + inner.n * 10;
        inner.recs.push(Rec {
            id,
            camera,
            reason: 2,
            start,
            recording: true,
        });
    } else {
        for r in inner.recs.iter_mut().filter(|r| r.camera == camera) {
            r.recording = false;
        }
    }
}

async fn motion(State(s): State<Arc<Shared>>, Path((camera, on)): Path<(i64, String)>) -> StatusCode {
    set_motion(&s, camera, on == "on");
    StatusCode::NO_CONTENT
}

async fn expire(State(s): State<Arc<Shared>>) -> StatusCode {
    s.inner.lock().expect("poisoned").sids.clear();
    StatusCode::NO_CONTENT
}

async fn state(State(s): State<Arc<Shared>>) -> axum::Json<Stats> {
    axum::Json(s.inner.lock().expect("poisoned").stats.clone())
}

/// mediamtx's HTTP auth: publishing is free; reading needs the account and
/// a stream key the API handed out that hasn't expired.
async fn rtsp_auth(State(s): State<Arc<Shared>>, body: Bytes) -> StatusCode {
    let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    if v["action"] == "publish" {
        return StatusCode::OK;
    }
    let mut inner = s.inner.lock().expect("poisoned");
    let user_ok = v["user"].as_str() == Some(inner.opts.account.as_str());
    let key_ok = v["password"]
        .as_str()
        .is_some_and(|k| inner.keys.get(k).is_some_and(|until| Instant::now() < *until));
    if user_ok && key_ok {
        inner.stats.rtsp_ok += 1;
        StatusCode::OK
    } else {
        // mediamtx asks first without a login; only a wrong one counts.
        if !v["user"].as_str().unwrap_or_default().is_empty() {
            inner.stats.rtsp_refused += 1;
        }
        StatusCode::UNAUTHORIZED
    }
}

fn ok(data: Value) -> Response {
    axum::Json(json!({ "success": true, "data": data })).into_response()
}

fn err(code: i64) -> Response {
    axum::Json(json!({ "success": false, "error": { "code": code } })).into_response()
}

async fn query() -> Response {
    ok(json!({
        "SYNO.API.Auth": { "path": "entry.cgi", "minVersion": 1, "maxVersion": 7 },
        "SYNO.SurveillanceStation.Camera": { "path": "entry.cgi", "minVersion": 1, "maxVersion": 9 },
        "SYNO.SurveillanceStation.Recording": { "path": "entry.cgi", "minVersion": 1, "maxVersion": 6 },
    }))
}

fn params(query: Option<String>, body: &[u8]) -> HashMap<String, String> {
    let mut out: HashMap<String, String> = url::form_urlencoded::parse(query.unwrap_or_default().as_bytes())
        .into_owned()
        .collect();
    out.extend(url::form_urlencoded::parse(body).into_owned());
    out
}

async fn entry(State(s): State<Arc<Shared>>, RawQuery(q): RawQuery, body: Bytes) -> Response {
    let p = params(q, &body);
    let get = |k: &str| p.get(k).cloned().unwrap_or_default();
    let api = get("api");
    let method = get("method");
    {
        let mut inner = s.inner.lock().expect("poisoned");
        *inner.stats.calls.entry(format!("{api} {method}")).or_default() += 1;
    }
    if api == "SYNO.API.Auth" {
        return auth(&s, &method, &p);
    }
    let mut inner = s.inner.lock().expect("poisoned");
    if !inner.sids.contains(&get("_sid")) {
        inner.stats.expired_answers += 1;
        return err(119);
    }
    match (api.as_str(), method.as_str()) {
        ("SYNO.SurveillanceStation.Camera", "List") => {
            let cams: Vec<Value> = inner
                .opts
                .cameras
                .iter()
                .map(|c| {
                    json!({
                        "id": c.id, "newName": c.name, "name": c.name, "model": c.model, "vendor": c.vendor,
                        "status": c.status, "enabled": c.status != 7, "videoCodec": c.video_codec, "audioCodec": c.audio_codec,
                        "ip": "10.13.13.20", "port": 80,
                        "stream1": { "resolution": c.resolution, "fps": 10 }, "stream2": { "resolution": "640x360", "fps": 10 },
                    })
                })
                .collect();
            ok(json!({ "total": cams.len(), "cameras": cams }))
        }
        ("SYNO.SurveillanceStation.Camera", "GetLiveViewPath") => {
            let ids: Vec<i64> = get("idList").split(',').filter_map(|i| i.trim().parse().ok()).collect();
            let mut out = Vec::new();
            for id in ids {
                if !inner.opts.cameras.iter().any(|c| c.id == id) {
                    continue;
                }
                inner.n += 1;
                let key = inner
                    .opts
                    .fixed_key
                    .clone()
                    .unwrap_or_else(|| format!("5715{:028x}", u64::try_from(inner.n).unwrap_or(0) * 7919));
                let until = Instant::now() + inner.opts.key_ttl;
                inner.keys.insert(key.clone(), until);
                inner.stats.live_paths += 1;
                let o = &inner.opts;
                out.push(json!({
                    "id": id,
                    "rtspPath": format!("rtsp://{}:{key}@{}:{}/{}", o.account, o.rtsp_host, o.rtsp_port, o.path_form.replace("{id}", &id.to_string())),
                    "multicstPath": format!("rtsp://{}:{key}@{}:{}/Sms={id}.multicast", o.account, o.rtsp_host, o.rtsp_port),
                    "mjpegHttpPath": format!("http://{}:5000/webapi/entry.cgi?api=SYNO.SurveillanceStation.VideoStreaming&cameraId={id}&StmKey={key}", o.rtsp_host),
                }));
            }
            if out.is_empty() { err(401) } else { ok(json!(out)) }
        }
        ("SYNO.SurveillanceStation.Camera", "GetSnapshot") => {
            let id: i64 = get("id").parse().unwrap_or(0);
            if !inner.opts.cameras.iter().any(|c| c.id == id) {
                return err(400);
            }
            inner.stats.snapshots += 1;
            ([(header::CONTENT_TYPE, "image/jpeg")], JPEG).into_response()
        }
        ("SYNO.SurveillanceStation.Recording", "List") => {
            inner.stats.recording_lists += 1;
            let camera: i64 = get("cameraIds").parse().unwrap_or(0);
            let from: i64 = get("fromTime").parse().unwrap_or(0);
            let limit: usize = get("limit").parse().unwrap_or(20);
            let mut recs: Vec<&Rec> = inner.recs.iter().filter(|r| r.camera == camera && r.start >= from).collect();
            recs.sort_by_key(|r| std::cmp::Reverse(r.start));
            let events: Vec<Value> = recs
                .into_iter()
                .take(limit)
                .map(|r| json!({ "id": r.id, "cameraId": r.camera, "reason": r.reason, "startTime": r.start, "stopTime": if r.recording { 0 } else { r.start + 5 }, "recording": r.recording }))
                .collect();
            ok(json!({ "total": events.len(), "events": events }))
        }
        _ => err(103),
    }
}

fn auth(s: &Shared, method: &str, p: &HashMap<String, String>) -> Response {
    let mut inner = s.inner.lock().expect("poisoned");
    match method {
        "login" => {
            if inner.stats.blocked {
                return err(407);
            }
            if p.get("session").map(String::as_str) != Some("SurveillanceStation") || p.get("format").map(String::as_str) != Some("sid") {
                return err(101);
            }
            let good = p.get("account") == Some(&inner.opts.account) && p.get("passwd") == Some(&inner.opts.password);
            if !good {
                inner.stats.refused += 1;
                if inner.stats.refused >= inner.opts.lock_after {
                    inner.stats.blocked = true;
                }
                return err(400);
            }
            inner.stats.logins += 1;
            let sid = format!("fake-sid-{:04}", inner.stats.logins);
            inner.sids.push(sid.clone());
            ok(json!({ "sid": sid, "did": "fake-device-id", "is_portal_port": false }))
        }
        "logout" => {
            if let Some(sid) = p.get("_sid") {
                inner.sids.retain(|s| s != sid);
            }
            ok(Value::Null)
        }
        _ => err(103),
    }
}
