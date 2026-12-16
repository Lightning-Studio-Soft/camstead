//! Wyze's app API, for the account's cameras: the device list, the event
//! list, and a camera's live-view signalling.
//!
//! - `v2/home_page/get_object_list` (go2rtc's `pkg/wyze`, MIT): the
//!   devices, each with its `mac`, `product_model`, `nickname`,
//!   `firmware_ver`, `conn_state` (1 online) and `device_params` (the last
//!   thumbnail, `camera_thumbnails`, an object or a list as clients have
//!   seen it). Cameras and doorbells are `product_type` `Camera` or
//!   `Doorbell`.
//! - `v2/device/get_event_list` (wyze-sdk, Unlicense, read): the events of
//!   a list of cameras between two times, at most 20 a call, each with its
//!   `event_value` (motion 1, 6, 7 and 13, a doorbell's press 10, a face
//!   12), its AI tags (`tag_list`: a person 101, a face 101001, a vehicle
//!   102, a pet 103, a baby crying 800001) and pictures (`file_list`, type
//!   1).
//! - `app.wyzecam.com/app/v4/camera/get-streams` (wyze-api, wyze-node,
//!   wyze-snapshot, MIT; the call Wyze's web viewer makes): for provider
//!   `webrtc`, a Kinesis Video Streams signalling address already signed
//!   for a viewer, and ICE servers; signed as the web viewer does
//!   ([`crate::auth::web_signature`]).
//!
//! Wyze names its rate limits only in its answers' headers
//! (`X-RateLimit-Remaining`, `X-RateLimit-Reset-By`): with few left, the
//! account holds every call until the window resets.

use std::time::Duration;

use camstead_cloudkeys::webrtc::IceServer;
use camstead_core::api::{Capabilities, Detection};
use camstead_core::driver::{DriverError, MakerCloudError};
use serde_json::{Value, json};
use tracing::debug;

use crate::auth::{self, Account, AppCode, AuthError, MAKER, sv, without_url};

/// A call to Wyze's cloud that failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ApiError {
    #[error(transparent)]
    Auth(AuthError),
    #[error("Wyze's cloud didn't answer: {0}")]
    Offline(String),
    /// `3019`, or the stream's `iot-state`: the camera isn't connected.
    #[error("Wyze says the camera is offline")]
    CameraOffline,
    /// The stream's `iot-power`: the camera is turned off in Wyze's app.
    #[error("the camera is turned off in Wyze's app")]
    TurnedOff,
    #[error("Wyze answered {0}")]
    Status(u16),
    #[error("{0}")]
    Other(String),
}

impl From<ApiError> for DriverError {
    fn from(e: ApiError) -> Self {
        match e {
            ApiError::Auth(a) => a.into(),
            ApiError::Offline(m) => DriverError::maker(MAKER, MakerCloudError::Unreachable(m)),
            ApiError::CameraOffline => DriverError::Offline("Wyze says the camera is offline".into()),
            ApiError::TurnedOff => DriverError::Offline("the camera is turned off in Wyze's app".into()),
            ApiError::Status(s) => DriverError::Other(format!("Wyze answered {s}")),
            ApiError::Other(m) => DriverError::Other(m),
        }
    }
}

/// What a Wyze model is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Model {
    pub code: &'static str,
    pub name: &'static str,
    pub battery: bool,
    pub doorbell: bool,
    /// Whether Wyze's web viewer can play it (`get-streams` with
    /// `webrtc`); `false` for the models no client reaches that way.
    pub webrtc: bool,
}

/// Wyze's models, as the clients name them (ha-wyzeapi, Apache-2.0;
/// homebridge-wyze-smart-home and wyze-sdk, read). Battery cameras as
/// ha-wyzeapi lists them.
pub const MODELS: &[Model] = &[
    // TUTK only: no web viewer, no WebRTC.
    Model::new("WYZEC1", "Cam v1").no_webrtc(),
    Model::new("WYZEC1-JZ", "Cam v2"),
    Model::new("WYZE_CAKP2JFUS", "Cam v3"),
    Model::new("HL_CAM3P", "Cam v3 Pro"),
    Model::new("HL_CAM4", "Cam v4"),
    Model::new("WYZECP1_JEF", "Cam Pan"),
    Model::new("HL_PAN2", "Cam Pan v2"),
    Model::new("HL_PAN3", "Cam Pan v3"),
    Model::new("HL_PANP", "Cam Pan Pro"),
    // Agora ("lake") only, H.265: not Kinesis.
    Model::new("HL_PAN4", "Cam Pan v4").no_webrtc(),
    Model::new("HL_CFL2", "Cam Floodlight v2"),
    Model::new("LD_CFP", "Cam Floodlight Pro"),
    Model::new("WVOD1", "Cam Outdoor").battery(),
    Model::new("HL_WCO2", "Cam Outdoor v2").battery(),
    Model::new("AN_RSCW", "Battery Cam Pro").battery(),
    Model::new("WYZEDB3", "Video Doorbell").doorbell(),
    Model::new("HL_DB2", "Video Doorbell v2").doorbell(),
    Model::new("GW_BE1", "Video Doorbell Pro").doorbell().battery(),
    Model::new("AN_RDB1", "Video Doorbell Pro 2").doorbell(),
    Model::new("GW_DBD", "Duo Cam Doorbell").doorbell().battery(),
    Model::new("GW_GC1", "Cam OG"),
    Model::new("GW_GC2", "Cam OG Telephoto 3x"),
    Model::new("GW_DUO", "Duo Cam Pan"),
    Model::new("GW_WC", "Window Cam"),
    Model::new("HL_BC", "Bulb Cam"),
];

impl Model {
    const fn new(code: &'static str, name: &'static str) -> Self {
        Self {
            code,
            name,
            battery: false,
            doorbell: false,
            webrtc: true,
        }
    }

    const fn battery(mut self) -> Self {
        self.battery = true;
        self
    }

    const fn doorbell(mut self) -> Self {
        self.doorbell = true;
        self
    }

    const fn no_webrtc(mut self) -> Self {
        self.webrtc = false;
        self
    }

    pub fn of(code: &str) -> Option<&'static Model> {
        MODELS.iter().find(|m| m.code.eq_ignore_ascii_case(code.trim()))
    }
}

/// One camera or doorbell of the account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Camera {
    /// Wyze's id for it (its MAC, as Wyze writes it).
    pub mac: String,
    /// `product_model` (`WYZE_CAKP2JFUS`).
    pub model_code: String,
    pub nickname: String,
    pub firmware: Option<String>,
    pub online: bool,
    pub battery: bool,
    pub doorbell: bool,
    pub webrtc: bool,
    /// Wyze's last thumbnail: its presigned link and when (ms), if any.
    pub thumbnail: Option<(String, Option<u64>)>,
    /// Its TUTK keys and address at home, when it speaks TUTK with DTLS
    /// there (ADR 0082); never printed.
    pub local: Option<crate::local::LocalKeys>,
}

impl Camera {
    /// One device of the list, if it's a camera or a doorbell.
    pub fn from_json(v: &Value) -> Option<Self> {
        let kind = v["product_type"].as_str().unwrap_or_default();
        if !kind.eq_ignore_ascii_case("Camera") && !kind.eq_ignore_ascii_case("Doorbell") {
            return None;
        }
        let mac = v["mac"].as_str().map(str::trim).filter(|m| valid_mac(m))?.to_string();
        let model_code = v["product_model"].as_str().unwrap_or_default().trim().to_string();
        let known = Model::of(&model_code);
        let p = &v["device_params"];
        Some(Self {
            nickname: v["nickname"].as_str().map(str::trim).unwrap_or_default().to_string(),
            firmware: v["firmware_ver"]
                .as_str()
                .map(str::trim)
                .filter(|f| !f.is_empty())
                .map(str::to_string),
            online: v["conn_state"].as_i64() == Some(1) || v["conn_state"].as_str() == Some("1"),
            battery: known.is_some_and(|m| m.battery),
            doorbell: known.is_some_and(|m| m.doorbell) || kind.eq_ignore_ascii_case("Doorbell"),
            webrtc: known.is_none_or(|m| m.webrtc),
            thumbnail: thumbnail_of(&p["camera_thumbnails"]),
            local: crate::local::keys_of(v),
            model_code,
            mac,
        })
    }

    /// The model's name (its code when Wyze has a newer one).
    pub fn model(&self) -> String {
        Model::of(&self.model_code).map_or_else(|| self.model_code.clone(), |m| m.name.to_string())
    }

    pub fn name(&self) -> String {
        if self.nickname.is_empty() {
            self.model()
        } else {
            self.nickname.clone()
        }
    }

    pub fn capabilities(&self) -> Capabilities {
        let mut detections = vec![Detection::Motion, Detection::Person, Detection::Vehicle, Detection::Pet];
        if self.doorbell {
            detections.push(Detection::Visitor);
        }
        Capabilities {
            // The live view carries its sound; talk only at home (ADR 0082,
            // set by the driver once a session said so).
            audio: true,
            // Wyze's last thumbnail or an event's picture: never a new one
            // (it would wake a battery camera).
            snapshot: true,
            detections,
            battery: self.battery,
            cloud_video: Some(crate::BRAND.to_string()),
            // At home over TUTK first, Wyze's cloud only with the yes.
            local_video: self.local.is_some(),
            ..Capabilities::default()
        }
    }
}

/// Whether `m` is a Wyze device id the hub keeps (its MAC, without
/// separators, or with them).
pub fn valid_mac(m: &str) -> bool {
    (6..=32).contains(&m.len()) && m.chars().all(|c| c.is_ascii_alphanumeric() || c == ':' || c == '_' || c == '-')
}

/// `camera_thumbnails`: `{thumbnails_url, thumbnails_ts}`, or a list of
/// `{url, ts}` (wyze-api has seen both).
fn thumbnail_of(v: &Value) -> Option<(String, Option<u64>)> {
    let (url, ts) = match v {
        Value::Array(a) => {
            let t = a.iter().max_by_key(|t| t["ts"].as_u64().unwrap_or(0))?;
            (t["url"].as_str()?, t["ts"].as_u64())
        }
        Value::Object(_) => (v["thumbnails_url"].as_str()?, v["thumbnails_ts"].as_u64()),
        _ => return None,
    };
    let url = url.trim();
    (url.starts_with("https://") || url.starts_with("http://")).then(|| (url.to_string(), ts))
}

/// The account's cameras and doorbells.
pub async fn cameras(account: &Account) -> Result<Vec<Camera>, ApiError> {
    let data = app_call(account, "v2/home_page/get_object_list", sv::OBJECT_LIST, json!({})).await?;
    let mut all: Vec<Camera> = data["device_list"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Camera::from_json)
        .collect();
    // Wyze's order isn't stable: by name, then id, so channels keep theirs.
    all.sort_by(|a, b| a.name().to_lowercase().cmp(&b.name().to_lowercase()).then(a.mac.cmp(&b.mac)));
    Ok(all)
}

/// One event of a camera.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub id: String,
    pub mac: String,
    /// When (ms since 1970, Wyze's clock).
    pub ts: u64,
    pub value: String,
    pub tags: Vec<u64>,
    /// Its picture (`file_list` type 1), a presigned link.
    pub picture: Option<String>,
}

impl Event {
    pub fn from_json(v: &Value) -> Option<Self> {
        let num = |x: &Value| x.as_u64().or_else(|| x.as_str().and_then(|s| s.trim().parse().ok()));
        let tags = v["tag_list"]
            .as_array()
            .into_iter()
            .flatten()
            .chain(v["event_params"]["ai_tag_list"].as_array().into_iter().flatten())
            .filter_map(num)
            .collect();
        let picture = v["file_list"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|f| num(&f["type"]).or_else(|| num(&f["file_type"])) == Some(1))
            .and_then(|f| f["url"].as_str().or(f["file_url"].as_str()))
            .map(str::to_string);
        Some(Self {
            id: v["event_id"]
                .as_str()
                .map(str::to_string)
                .or_else(|| v["event_id"].as_u64().map(|n| n.to_string()))?,
            mac: v["device_mac"].as_str()?.to_string(),
            ts: num(&v["event_ts"]).unwrap_or(0),
            value: v["event_value"]
                .as_str()
                .map(str::to_string)
                .or_else(|| v["event_value"].as_u64().map(|n| n.to_string()))
                .unwrap_or_default(),
            tags,
            picture,
        })
    }

    /// What the hub makes of it: a press, a person…, or plain motion.
    pub fn detections(&self) -> Vec<Detection> {
        let mut out = Vec::new();
        if self.value == "10" {
            out.push(Detection::Visitor);
        }
        for t in &self.tags {
            let d = match t {
                101 | 101001 => Detection::Person,
                102 => Detection::Vehicle,
                103 | 800002 | 800003 => Detection::Pet,
                800001 => Detection::Cry,
                _ => continue,
            };
            if !out.contains(&d) {
                out.push(d);
            }
        }
        if self.value == "12" && !out.contains(&Detection::Person) {
            out.push(Detection::Person);
        }
        if matches!(self.value.as_str(), "1" | "6" | "7" | "13") || (out.is_empty() && self.value != "2") {
            out.insert(0, Detection::Motion);
        }
        out
    }
}

/// The newest events of `macs` since `begin_ms` (at most 20, the newest
/// first).
pub async fn events(account: &Account, macs: &[String], begin_ms: u64, end_ms: u64) -> Result<Vec<Event>, ApiError> {
    let extra = json!({
        "device_mac_list": macs,
        "begin_time": begin_ms,
        "end_time": end_ms,
        "event_value_list": [],
        "event_tag_list": [],
        "event_type": "1",
        "count": 20,
        "order_by": 2,
    });
    let data = app_call(account, "v2/device/get_event_list", sv::EVENT_LIST, extra).await?;
    Ok(data["event_list"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Event::from_json)
        .collect())
}

/// A camera's live-view signalling.
#[derive(Clone, PartialEq, Eq)]
pub struct Signalling {
    /// A Kinesis Video Streams channel's address, signed for a viewer (or
    /// Wyze's own server speaking the same messages).
    pub url: String,
    pub ice: Vec<IceServer>,
}

impl std::fmt::Debug for Signalling {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Its address is a credential: never printed.
        f.write_str("Signalling")
    }
}

/// A signed address Wyze sent with its percent signs encoded once more
/// (`%252F`, seen from the Floodlight Pro; Kinesis then refuses it):
/// one layer undone, up to three times (ha-wyzeapi's fix).
pub fn unwrap_url(url: &str) -> String {
    let mut u = url.trim().to_string();
    for _ in 0..3 {
        if !u.contains("%25") {
            break;
        }
        u = u.replace("%25", "%");
    }
    u
}

/// Reads `get-streams`' answer for one camera.
pub fn signalling_of(v: &Value) -> Result<Signalling, ApiError> {
    let entry = v["data"]
        .as_array()
        .and_then(|a| a.first())
        .ok_or_else(|| ApiError::Other("Wyze's stream answer had no camera".into()))?;
    let state = &entry["property"];
    if state["iot-device::iot-state"].as_i64().is_some_and(|s| s != 1) {
        return Err(ApiError::CameraOffline);
    }
    if state["iot-device::iot-power"].as_i64().is_some_and(|s| s != 1) {
        return Err(ApiError::TurnedOff);
    }
    let p = &entry["params"];
    let url = p["signaling_url"]
        .as_str()
        .map(unwrap_url)
        .filter(|u| u.starts_with("wss://") || u.starts_with("ws://"))
        .ok_or_else(|| ApiError::Other("Wyze gave this camera no WebRTC live view".into()))?;
    let ice = p["ice_servers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(IceServer::from_json)
        .collect();
    Ok(Signalling { url, ice })
}

/// Asks Wyze for `camera`'s live view over WebRTC, as its web viewer does.
pub async fn signalling(account: &Account, camera: &Camera) -> Result<Signalling, ApiError> {
    let url = account
        .endpoints()
        .web
        .join("app/v4/camera/get-streams")
        .map_err(|_| ApiError::Other("a bad path".into()))?;
    for attempt in 0..2 {
        if let Some(secs) = account.held_for() {
            return Err(ApiError::Auth(AuthError::RateLimited(Some(secs))));
        }
        let access = account.access_token().await.map_err(ApiError::Auth)?;
        let body = json!({
            "device_list": [{
                "device_id": camera.mac,
                "device_model": camera.model_code,
                "provider": "webrtc",
                "parameters": { "use_trickle": true },
            }],
            "nonce": auth::now_ms().to_string(),
        })
        .to_string();
        let r = account
            .http()
            .post(url.clone())
            .header("appid", auth::web::APP_ID)
            .header("appinfo", auth::web::APP_INFO)
            .header("access_token", &access)
            .header("authorization", &access)
            .header("signature2", auth::web_signature(&access, body.as_bytes()))
            .header("requestid", (auth::now_ms() % 100_000).to_string())
            .header("content-type", "application/json; charset=utf-8")
            .body(body)
            .send()
            .await
            .map_err(|e| ApiError::Offline(without_url(e)))?;
        let said = read(account, r).await?;
        match auth::app_code(&said) {
            AppCode::Ok => return signalling_of(&said),
            AppCode::AccessToken if attempt == 0 => account.forget_token(&access),
            other => return Err(code_error(account, other)),
        }
    }
    Err(ApiError::Auth(AuthError::Revoked))
}

/// The status and rate headers of an answer, then its JSON.
async fn read(account: &Account, r: reqwest::Response) -> Result<Value, ApiError> {
    let status = r.status();
    let wait = auth::wait_of(r.headers(), chrono::Utc::now());
    if let Some(s) = wait {
        debug!(seconds = s, "Wyze's rate limit is nearly used up: holding calls");
        account.hold(Some(s));
    }
    if status.as_u16() == 429 {
        account.hold(wait.or(Some(60)));
        return Err(ApiError::Auth(AuthError::RateLimited(wait)));
    }
    if status.is_server_error() {
        return Err(ApiError::Offline(format!("Wyze answered {status}")));
    }
    if !status.is_success() && status.as_u16() != 401 {
        return Err(ApiError::Status(status.as_u16()));
    }
    r.json()
        .await
        .map_err(|e| ApiError::Other(format!("Wyze's answer didn't read: {}", without_url(e))))
}

fn code_error(account: &Account, code: AppCode) -> ApiError {
    match code {
        AppCode::Ok => ApiError::Other("no error".into()),
        AppCode::AccessToken | AppCode::RefreshToken => ApiError::Auth(AuthError::Revoked),
        AppCode::RateLimited => {
            account.hold(Some(60));
            ApiError::Auth(AuthError::RateLimited(Some(60)))
        }
        AppCode::Offline => ApiError::CameraOffline,
        AppCode::Other(c) => ApiError::Other(format!("Wyze answered code {c}")),
    }
}

/// A call to the app API with the account's token: a refused token
/// (`2001`) refreshes and tries once more. The answer's `data`.
pub async fn app_call(account: &Account, path: &str, sv: &str, extra: Value) -> Result<Value, ApiError> {
    let url = account
        .endpoints()
        .app
        .join(path)
        .map_err(|_| ApiError::Other("a bad path".into()))?;
    for attempt in 0..2 {
        if let Some(secs) = account.held_for() {
            return Err(ApiError::Auth(AuthError::RateLimited(Some(secs))));
        }
        let access = account.access_token().await.map_err(ApiError::Auth)?;
        let mut body = auth::app_body(Some(&access), &account.login().pid, sv);
        if let (Some(b), Some(e)) = (body.as_object_mut(), extra.as_object()) {
            for (k, v) in e {
                b.insert(k.clone(), v.clone());
            }
        }
        let r = account
            .http()
            .post(url.clone())
            .json(&body)
            .send()
            .await
            .map_err(|e| ApiError::Offline(without_url(e)))?;
        let said = read(account, r).await?;
        match auth::app_code(&said) {
            AppCode::Ok => return Ok(said["data"].clone()),
            AppCode::AccessToken if attempt == 0 => account.forget_token(&access),
            other => return Err(code_error(account, other)),
        }
    }
    Err(ApiError::Auth(AuthError::Revoked))
}

/// How long a picture link may take.
pub const PICTURE_WAIT: Duration = Duration::from_secs(10);

#[cfg(test)]
mod tests {
    use super::*;

    fn device(model: &str, kind: &str) -> Value {
        // The shape go2rtc reads (fields made up).
        json!({"mac": "2CAA8E000001", "product_model": model, "product_type": kind, "nickname": "Porch",
               "firmware_ver": "4.36.11.5859", "conn_state": 1,
               "device_params": {"p2p_id": "FAKE", "ip": "192.0.2.10",
                                 "camera_thumbnails": {"thumbnails_url": "https://wyze-thumbs.s3.amazonaws.com/x.jpg?X-Amz-Signature=s", "thumbnails_ts": 1761200000000u64}}})
    }

    #[test]
    fn cameras_and_doorbells_from_the_device_list() {
        let c = Camera::from_json(&device("WYZE_CAKP2JFUS", "Camera")).unwrap();
        assert_eq!(
            (c.model().as_str(), c.name().as_str(), c.online, c.battery, c.doorbell),
            ("Cam v3", "Porch", true, false, false)
        );
        assert!(c.thumbnail.as_ref().unwrap().0.starts_with("https://"));
        assert_eq!(c.capabilities().cloud_video.as_deref(), Some("wyze"));
        let d = Camera::from_json(&device("GW_BE1", "Camera")).unwrap();
        assert!(d.doorbell && d.battery && d.capabilities().detections.contains(&Detection::Visitor));
        let b = Camera::from_json(&device("AN_RSCW", "Camera")).unwrap();
        assert!(b.battery && b.webrtc);
        assert!(!Camera::from_json(&device("HL_PAN4", "Camera")).unwrap().webrtc, "Agora only");
        assert!(Camera::from_json(&device("WLPP1", "Plug")).is_none());
        let mut list = device("HL_CAM4", "Camera");
        list["device_params"]["camera_thumbnails"] = json!([{"url": "https://a/1.jpg", "ts": 1}, {"url": "https://a/2.jpg", "ts": 2}]);
        assert_eq!(Camera::from_json(&list).unwrap().thumbnail.unwrap().0, "https://a/2.jpg");
        let unknown = Camera::from_json(&device("NEW_MODEL", "Camera")).unwrap();
        assert_eq!(unknown.model(), "NEW_MODEL");
    }

    #[test]
    fn events_say_what_they_saw() {
        let e = |value: &str, tags: Value| {
            Event::from_json(
                &json!({"event_id": "e1", "device_mac": "2CAA8E000001", "event_ts": 1761200000000u64,
                                     "event_value": value, "tag_list": tags,
                                     "file_list": [{"type": 2, "url": "https://v"}, {"type": 1, "url": "https://p"}]}),
            )
            .unwrap()
        };
        assert_eq!(e("1", json!([])).detections(), [Detection::Motion]);
        assert_eq!(e("13", json!([101])).detections(), [Detection::Motion, Detection::Person]);
        assert_eq!(e("10", json!([])).detections(), [Detection::Visitor]);
        assert_eq!(
            e("1", json!([102, 103])).detections(),
            [Detection::Motion, Detection::Vehicle, Detection::Pet]
        );
        assert!(e("2", json!([])).detections().is_empty(), "a sound alone isn't motion");
        assert_eq!(e("1", json!([])).picture.as_deref(), Some("https://p"));
    }

    #[test]
    fn the_stream_answer_and_its_quirks() {
        let ok = json!({"code": "1", "data": [{"device_id": "2CAA8E000001", "provider": "webrtc",
            "property": {"iot-device::iot-state": 1, "iot-device::iot-power": 1},
            "params": {"signaling_url": "wss://m-1.kinesisvideo.us-west-2.amazonaws.com/?X-Amz-ChannelARN=arn%253Aaws&X-Amz-Signature=s",
                       "ice_servers": [{"url": "stun:stun.kinesisvideo.us-west-2.amazonaws.com:443"},
                                       {"url": "turn:192.0.2.1:443?transport=udp", "username": "u", "credential": "c"}],
                       "auth_token": ""}}]});
        let s = signalling_of(&ok).unwrap();
        assert!(
            s.url.contains("arn%3Aaws") && !s.url.contains("%25"),
            "one layer of encoding undone"
        );
        assert_eq!(s.ice.len(), 2);
        assert_eq!(format!("{s:?}"), "Signalling");
        let mut off = ok.clone();
        off["data"][0]["property"]["iot-device::iot-state"] = json!(0);
        assert_eq!(signalling_of(&off), Err(ApiError::CameraOffline));
        let mut power = ok.clone();
        power["data"][0]["property"]["iot-device::iot-power"] = json!(0);
        assert_eq!(signalling_of(&power), Err(ApiError::TurnedOff));
        assert_eq!(unwrap_url("wss://x/?a=%25253A"), "wss://x/?a=%3A");
        assert_eq!(unwrap_url("wss://x/?a=b+c%2F"), "wss://x/?a=b+c%2F", "a plus and one layer stay");
    }
}
