//! A Synology NAS's Surveillance Station Web API: `query.cgi`'s
//! `SYNO.API.Info` (no login: the probe, and where each API lives), the
//! login (`SYNO.API.Auth`, `session=SurveillanceStation`, `format=sid`,
//! POST so the password stays out of the URL), then each call with `_sid`.
//!
//! **A refused password is sent once**, then held 30 minutes for that NAS
//! and login: DSM's auto block bans an address after ten failed logins in
//! five minutes (`407` after that). A session that ended (`105`, `106`,
//! `119`) logs in again once; that isn't a new try of a wrong password,
//! the password was taken before.
//!
//! Facts from Synology's "Surveillance Station Web API" (v3.11) and "DSM
//! Login Web API Guide", read for facts only, and py-synologydsm-api (MIT).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use camstead_bridge::{Endpoint, Guard, Trust, login_key};
use camstead_core::driver::DriverError;
use serde::Deserialize;
use serde_json::Value;
use tokio::sync::Mutex;
use tracing::{debug, info};

/// How long things take; tests shorten them.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    pub request: Duration,
    pub hold: Duration,
    /// How often a watched camera's recordings are read for events.
    pub poll: Duration,
    pub pulse: Duration,
    pub event_ttl: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            request: Duration::from_secs(10),
            hold: camstead_bridge::guard::HOLD,
            poll: Duration::from_secs(4),
            pulse: Duration::from_secs(5),
            event_ttl: Duration::from_secs(10 * 60),
        }
    }
}

#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    #[error("the NAS refused the account or password")]
    Refused,
    #[error("the NAS refused this login; {0}")]
    Held(String),
    #[error("this account asks for a 2-step code: use a Surveillance Station account without it")]
    TwoStep,
    #[error("this account may not use Surveillance Station")]
    NoPermission,
    #[error("the NAS blocked the hub's address after failed logins (DSM's auto block)")]
    Blocked,
    #[error("the account's password expired: change it in DSM")]
    Expired,
    #[error("Surveillance Station isn't installed or running on this NAS")]
    NoSurveillance,
    #[error("the NAS's certificate changed since its cameras were added; add them again")]
    CertChanged,
    #[error("nothing answers at that address")]
    Unreachable,
    #[error("the NAS unreachable: {0}")]
    Offline(String),
    /// An API error code (`SYNO…` `error.code`).
    #[error("the NAS answered error {0}")]
    Code(i64),
    #[error("unexpected answer: {0}")]
    Bad(String),
}

impl Error {
    pub fn is_auth(&self) -> bool {
        matches!(self, Error::Refused | Error::Held(_))
    }
}

impl From<Error> for DriverError {
    fn from(e: Error) -> Self {
        match e {
            Error::Refused | Error::Held(_) => DriverError::AuthFailed,
            Error::Blocked => DriverError::LockedOut(None),
            e @ (Error::TwoStep | Error::Expired) => DriverError::InvalidSetting(e.to_string()),
            e @ (Error::NoPermission | Error::NoSurveillance) => DriverError::Unsupported(e.to_string()),
            e @ (Error::CertChanged | Error::Unreachable | Error::Offline(_)) => DriverError::Offline(e.to_string()),
            e @ (Error::Code(_) | Error::Bad(_)) => DriverError::Other(e.to_string()),
        }
    }
}

/// The login's error codes (SYNO.API.Auth).
fn login_error(code: i64) -> Error {
    match code {
        400 | 401 => Error::Refused,
        402 => Error::NoPermission,
        403 | 404 | 406 => Error::TwoStep,
        407 | 411 => Error::Blocked,
        408..=410 => Error::Expired,
        c => Error::Code(c),
    }
}

/// Where an API lives and its newest version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiInfo {
    pub path: String,
    pub max: u32,
}

/// What `SYNO.API.Info` says.
pub type Apis = HashMap<String, ApiInfo>;

pub const AUTH: &str = "SYNO.API.Auth";
pub const CAMERA: &str = "SYNO.SurveillanceStation.Camera";
pub const RECORDING: &str = "SYNO.SurveillanceStation.Recording";

/// The APIs the hub uses, with no login (the probe).
pub async fn info(http: &reqwest::Client, base: &str) -> Result<Apis, Error> {
    let url = format!("{base}/webapi/query.cgi?api=SYNO.API.Info&method=Query&version=1&query={AUTH},{CAMERA},{RECORDING}");
    let resp = http.get(&url).send().await.map_err(|e| {
        if e.is_connect() {
            Error::Unreachable
        } else {
            Error::Offline(camstead_bridge::transport_error(&e))
        }
    })?;
    let v: Value = resp.json().await.map_err(|_| Error::Bad("not a Synology's Web API".into()))?;
    if v["success"] != Value::Bool(true) {
        return Err(Error::Bad("not a Synology's Web API".into()));
    }
    let mut out = Apis::new();
    if let Some(map) = v["data"].as_object() {
        for (name, i) in map {
            if let Some(path) = i["path"].as_str() {
                out.insert(
                    name.clone(),
                    ApiInfo {
                        path: path.to_string(),
                        max: i["maxVersion"].as_u64().and_then(|n| u32::try_from(n).ok()).unwrap_or(1),
                    },
                );
            }
        }
    }
    if !out.contains_key(AUTH) {
        return Err(Error::Bad("not a Synology's Web API".into()));
    }
    Ok(out)
}

/// One of Surveillance Station's cameras (`Camera` `List`).
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct Camera {
    pub id: i64,
    #[serde(default, rename = "newName")]
    pub new_name: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub vendor: Option<String>,
    /// 1 normal, 3 disconnected, 7 disabled… (SS's camera status).
    #[serde(default)]
    pub status: i64,
    #[serde(default)]
    pub enabled: Option<bool>,
    /// 3 H.264, 6 H.265, 7 H.264+.
    #[serde(default, rename = "videoCodec")]
    pub video_codec: i64,
    /// 0 none, 2 G.711, 4 AAC…
    #[serde(default, rename = "audioCodec")]
    pub audio_codec: i64,
    #[serde(default)]
    pub stream1: Option<StreamInfo>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct StreamInfo {
    #[serde(default)]
    pub resolution: Option<String>,
    #[serde(default)]
    pub fps: Option<i64>,
}

impl Camera {
    pub fn display_name(&self) -> String {
        self.new_name
            .clone()
            .or_else(|| self.name.clone())
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| format!("Camera {}", self.id))
    }

    pub fn model(&self) -> Option<String> {
        let m = [self.vendor.as_deref(), self.model.as_deref()]
            .into_iter()
            .flatten()
            .filter(|s| !s.trim().is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        (!m.is_empty()).then_some(m)
    }

    pub fn online(&self) -> bool {
        self.status == 1 && self.enabled != Some(false)
    }

    pub fn disabled(&self) -> bool {
        self.status == 7 || self.enabled == Some(false)
    }

    pub fn codec(&self) -> &'static str {
        if self.video_codec == 6 { "h265" } else { "h264" }
    }

    pub fn size(&self) -> (u32, u32) {
        self.stream1
            .as_ref()
            .and_then(|s| s.resolution.as_deref())
            .and_then(|r| r.split_once('x'))
            .and_then(|(w, h)| Some((w.trim().parse().ok()?, h.trim().parse().ok()?)))
            .unwrap_or((0, 0))
    }
}

/// A recording, as `Recording` `List` gives it: an event while it records.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct Recording {
    #[serde(default)]
    pub id: Value,
    #[serde(default, rename = "cameraId")]
    pub camera_id: i64,
    /// 1 continuous, 2 motion, 3 alarm, 4 custom, 5 manual, 6 external, 7
    /// analytics, 8 edge, 9 action rule, 10 advanced continuous.
    #[serde(default)]
    pub reason: i64,
    #[serde(default, rename = "startTime")]
    pub start_time: i64,
    /// True while it's still recording.
    #[serde(default)]
    pub recording: bool,
}

impl Recording {
    pub fn key(&self) -> String {
        match &self.id {
            Value::String(s) => s.clone(),
            Value::Null => format!("{}-{}", self.camera_id, self.start_time),
            v => v.to_string(),
        }
    }

    /// Whether it's something seen (not continuous, manual or a schedule).
    pub fn is_event(&self) -> bool {
        matches!(self.reason, 2 | 3 | 4 | 6 | 7 | 8 | 9)
    }
}

/// One NAS's API, shared by its cameras.
pub struct Nas {
    endpoint: Endpoint,
    account: String,
    password: String,
    key: String,
    trust: Trust,
    http: reqwest::Client,
    guard: Arc<Guard>,
    timing: Timing,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    apis: Option<Apis>,
    sid: Option<String>,
}

impl std::fmt::Debug for Nas {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Nas").field("base", &self.endpoint.base()).finish_non_exhaustive()
    }
}

impl Nas {
    pub fn new(endpoint: Endpoint, account: &str, password: &str, trust: Trust, guard: Arc<Guard>, timing: Timing) -> Result<Self, Error> {
        let http = camstead_bridge::http_client(&trust, timing.request).map_err(Error::Bad)?;
        Ok(Self {
            key: login_key(&format!("{}://{}", endpoint.scheme.as_str(), endpoint.keep()), account, password),
            endpoint,
            account: account.to_string(),
            password: password.to_string(),
            trust,
            http,
            guard,
            timing,
            state: Mutex::new(State::default()),
        })
    }

    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }

    pub fn trust(&self) -> &Trust {
        &self.trust
    }

    pub fn timing(&self) -> Timing {
        self.timing
    }

    pub fn account(&self) -> &str {
        &self.account
    }

    fn transport(&self, e: &reqwest::Error) -> Error {
        if self.trust.refused() {
            Error::CertChanged
        } else if e.is_connect() {
            Error::Unreachable
        } else {
            Error::Offline(camstead_bridge::transport_error(e))
        }
    }

    async fn apis(&self, state: &mut State) -> Result<Apis, Error> {
        if let Some(a) = &state.apis {
            return Ok(a.clone());
        }
        let apis = info(&self.http, &self.endpoint.base()).await.map_err(|e| match e {
            Error::Unreachable if self.trust.refused() => Error::CertChanged,
            e => e,
        })?;
        if !apis.contains_key(CAMERA) {
            return Err(Error::NoSurveillance);
        }
        state.apis = Some(apis.clone());
        Ok(apis)
    }

    /// Logs in (the password's one try), unless a session is open.
    async fn sid(&self, state: &mut State) -> Result<String, Error> {
        if let Some(s) = &state.sid {
            return Ok(s.clone());
        }
        self.guard.check(&self.key).map_err(|h| Error::Held(h.to_string()))?;
        let apis = self.apis(state).await?;
        let auth = &apis[AUTH];
        let version = auth.max.clamp(3, 6).to_string();
        let form = [
            ("api", AUTH),
            ("version", version.as_str()),
            ("method", "login"),
            ("account", self.account.as_str()),
            ("passwd", self.password.as_str()),
            ("session", "SurveillanceStation"),
            ("format", "sid"),
        ];
        let resp = self
            .http
            .post(format!("{}/webapi/{}", self.endpoint.base(), auth.path))
            .form(&form)
            .send()
            .await
            .map_err(|e| self.transport(&e))?;
        let v: Value = resp.json().await.map_err(|_| Error::Bad("the login's answer isn't JSON".into()))?;
        if v["success"] != Value::Bool(true) {
            let e = login_error(v["error"]["code"].as_i64().unwrap_or(0));
            if e == Error::Refused {
                info!(nas = %self.endpoint.base(), "the NAS refused the login; not sending it again for 30 minutes");
                self.guard.refuse(&self.key);
            }
            return Err(e);
        }
        let sid = v["data"]["sid"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| Error::Bad("the login gave no session".into()))?
            .to_string();
        self.guard.accepted(&self.key);
        debug!(nas = %self.endpoint.base(), "Surveillance Station: logged in");
        state.sid = Some(sid.clone());
        Ok(sid)
    }

    /// The URL of a call, with the session (never logged).
    fn url(&self, apis: &Apis, api: &str, method: &str, version: u32, sid: &str, params: &[(&str, String)]) -> Result<reqwest::Url, Error> {
        let info = apis.get(api).ok_or(Error::NoSurveillance)?;
        let mut url =
            reqwest::Url::parse(&format!("{}/webapi/{}", self.endpoint.base(), info.path)).map_err(|e| Error::Bad(e.to_string()))?;
        {
            let mut q = url.query_pairs_mut();
            q.append_pair("api", api)
                .append_pair("method", method)
                .append_pair("version", &version.min(info.max).to_string());
            for (k, v) in params {
                q.append_pair(k, v);
            }
            q.append_pair("_sid", sid);
        }
        Ok(url)
    }

    /// One call: its raw answer (a JPEG for a snapshot, else JSON's
    /// `data`), logging in again once if the session ended.
    pub async fn call(&self, api: &str, method: &str, version: u32, params: &[(&str, String)]) -> Result<(Bytes, Value), Error> {
        for attempt in 0..2 {
            let (url, sid) = {
                let mut state = self.state.lock().await;
                let sid = self.sid(&mut state).await?;
                let apis = self.apis(&mut state).await?;
                (self.url(&apis, api, method, version, &sid, params)?, sid)
            };
            let resp = self.http.get(url).send().await.map_err(|e| self.transport(&e))?;
            let jpeg = resp
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .is_some_and(|t| t.starts_with("image/"));
            let body = resp.bytes().await.map_err(|e| self.transport(&e))?;
            debug!(nas = %self.endpoint.base(), api, method, bytes = body.len(), "Surveillance Station API");
            if jpeg {
                return Ok((body, Value::Null));
            }
            let v: Value = serde_json::from_slice(&body).map_err(|_| Error::Bad(format!("{api} {method} isn't JSON")))?;
            if v["success"] == Value::Bool(true) {
                return Ok((Bytes::new(), v["data"].clone()));
            }
            let code = v["error"]["code"].as_i64().unwrap_or(0);
            // The session ended: log in again, once.
            if attempt == 0 && matches!(code, 105 | 106 | 107 | 119) {
                let mut state = self.state.lock().await;
                if state.sid.as_deref() == Some(sid.as_str()) {
                    state.sid = None;
                }
                debug!(nas = %self.endpoint.base(), code, "Surveillance Station: the session ended; logging in again");
                continue;
            }
            return Err(match code {
                105 => Error::NoPermission,
                c => Error::Code(c),
            });
        }
        Err(Error::Bad("the session wouldn't stay open".into()))
    }

    /// Logs in now (the password's one try), if no session is open.
    pub async fn login(&self) -> Result<(), Error> {
        let mut state = self.state.lock().await;
        self.sid(&mut state).await.map(|_| ())
    }

    /// Every camera, by id.
    pub async fn cameras(&self) -> Result<Vec<Camera>, Error> {
        let params = [
            ("privCamType", "1".to_string()),
            ("basic", "true".to_string()),
            ("streamInfo", "true".to_string()),
            ("blFromCamList", "true".to_string()),
        ];
        let (_, data) = self.call(CAMERA, "List", 9, &params).await?;
        let mut cams: Vec<Camera> =
            serde_json::from_value(data["cameras"].clone()).map_err(|e| Error::Bad(format!("the camera list: {e}")))?;
        cams.sort_by_key(|c| c.id);
        Ok(cams)
    }

    /// The camera's live RTSP link (with its account and stream key in it):
    /// asked for each time, since the key expires.
    pub async fn live_path(&self, camera: i64) -> Result<String, Error> {
        let (_, data) = self.call(CAMERA, "GetLiveViewPath", 9, &[("idList", camera.to_string())]).await?;
        let list = data
            .as_array()
            .cloned()
            .or_else(|| data["pathInfos"].as_array().cloned())
            .unwrap_or_default();
        list.iter()
            .find(|p| p["id"].as_i64() == Some(camera))
            .or_else(|| list.first())
            .and_then(|p| p["rtspPath"].as_str())
            .map(str::to_string)
            .ok_or_else(|| Error::Bad("no live view path".into()))
    }

    pub async fn snapshot(&self, camera: i64) -> Result<Bytes, Error> {
        let (jpeg, _) = self
            .call(CAMERA, "GetSnapshot", 9, &[("id", camera.to_string()), ("profileType", "0".into())])
            .await?;
        if !jpeg.starts_with(&[0xff, 0xd8]) {
            return Err(Error::Bad("the snapshot isn't a JPEG".into()));
        }
        Ok(jpeg)
    }

    /// The camera's recordings that started since `from` (Unix seconds).
    pub async fn recordings(&self, camera: i64, from: i64) -> Result<Vec<Recording>, Error> {
        let params = [
            ("cameraIds", camera.to_string()),
            ("fromTime", from.to_string()),
            ("offset", "0".into()),
            ("limit", "50".into()),
        ];
        let (_, data) = self.call(RECORDING, "List", 6, &params).await?;
        let list = data["events"]
            .as_array()
            .or_else(|| data["recordings"].as_array())
            .cloned()
            .unwrap_or_default();
        Ok(list.into_iter().filter_map(|r| serde_json::from_value(r).ok()).collect())
    }
}

/// A live view path taken apart: its address with the host the owner typed
/// (the path may name another of the NAS's networks), and the login in it.
#[derive(Clone, PartialEq, Eq)]
pub struct LivePath {
    pub url: url::Url,
    pub username: String,
    pub password: String,
}

impl std::fmt::Debug for LivePath {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LivePath")
            .field("at", &camstead_bridge::redact::origin(self.url.as_str()))
            .finish_non_exhaustive()
    }
}

impl LivePath {
    pub fn parse(raw: &str, host: &str) -> Result<Self, Error> {
        let mut url = url::Url::parse(raw.trim()).map_err(|_| Error::Bad("the live view path didn't read".into()))?;
        if url.scheme() != "rtsp" {
            return Err(Error::Bad("the live view path isn't RTSP".into()));
        }
        let decode = |s: &str| percent_encoding::percent_decode_str(s).decode_utf8_lossy().into_owned();
        let username = decode(url.username());
        let password = url.password().map(decode).unwrap_or_default();
        let _ = url.set_username("");
        let _ = url.set_password(None);
        url.set_host(Some(host)).map_err(|_| Error::Bad("the NAS's address".into()))?;
        Ok(Self { url, username, password })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_live_path_comes_apart_at_the_typed_address() {
        let p = LivePath::parse(
            "rtsp://admin:faaa8c5e0d20b71038e35e7e3635b0ee@10.13.13.9:554/Sms=14.unicast",
            "nas.local",
        )
        .unwrap();
        assert_eq!(p.url.as_str(), "rtsp://nas.local:554/Sms=14.unicast");
        assert_eq!(
            (p.username.as_str(), p.password.as_str()),
            ("admin", "faaa8c5e0d20b71038e35e7e3635b0ee")
        );
        assert!(!format!("{p:?}").contains("faaa8c5e"));
        assert!(LivePath::parse("http://x/y", "h").is_err());
    }

    #[test]
    fn login_errors() {
        assert_eq!(login_error(400), Error::Refused);
        assert_eq!(login_error(403), Error::TwoStep);
        assert_eq!(login_error(407), Error::Blocked);
        assert_eq!(DriverError::from(Error::Blocked), DriverError::LockedOut(None));
        assert!(matches!(DriverError::from(Error::TwoStep), DriverError::InvalidSetting(_)));
    }

    #[test]
    fn cameras_read_as_listed() {
        let v = serde_json::json!({ "id": 3, "newName": "Gate", "model": "DS-2CD", "vendor": "Hikvision", "status": 1,
            "videoCodec": 6, "audioCodec": 2, "stream1": { "resolution": "2560x1440", "fps": 15 } });
        let c: Camera = serde_json::from_value(v).unwrap();
        assert_eq!(
            (c.display_name(), c.model().as_deref(), c.codec(), c.size()),
            ("Gate".to_string(), Some("Hikvision DS-2CD"), "h265", (2560, 1440))
        );
        assert!(c.online() && !c.disabled());
        let r: Recording =
            serde_json::from_value(serde_json::json!({ "id": 77, "cameraId": 3, "reason": 2, "startTime": 1, "recording": true })).unwrap();
        assert!(r.is_event() && r.recording);
        assert_eq!(r.key(), "77");
    }
}
