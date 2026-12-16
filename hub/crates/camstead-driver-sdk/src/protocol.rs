//! The external driver protocol, version 1 (`contracts/driver-protocol.md`):
//! JSON-RPC 2.0, one message per line, over the driver's stdin and stdout.
//!
//! These types are the single definition both sides use: the hub's client
//! (`camstead-extdriver`), the driver test kit and this SDK.

use std::collections::BTreeSet;
use std::fmt;

use camstead_driver_types::{Capabilities, Detection, DriverError, LightRequest, PtzRequest, StreamId, StreamInfo};
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncBufRead, AsyncBufReadExt};

/// The protocol version this crate speaks (`initialize`).
pub const PROTOCOL: u32 = 1;

/// The longest message either side accepts, newline excluded. A snapshot
/// travels as base64 in one line.
pub const MAX_LINE: usize = 16 * 1024 * 1024;

/// Method names, hub → driver unless noted.
pub mod methods {
    pub const INITIALIZE: &str = "initialize";
    pub const DISCOVER: &str = "discover";
    pub const PROBE: &str = "probe";
    pub const CONNECT: &str = "connect";
    pub const RESTORE: &str = "restore";
    pub const STREAM_SOURCE: &str = "streamSource";
    pub const SNAPSHOT: &str = "snapshot";
    pub const PTZ: &str = "ptz";
    pub const SIREN: &str = "siren";
    pub const PRIVACY: &str = "privacy";
    pub const SET_PRIVACY: &str = "setPrivacy";
    pub const LIGHT: &str = "light";
    pub const SET_LIGHT: &str = "setLight";
    pub const SUBSCRIBE: &str = "subscribe";
    pub const CLOSE: &str = "close";
    pub const SHUTDOWN: &str = "shutdown";
    /// Notification, driver → hub: the full set of active detections.
    pub const EVENT: &str = "event";
    /// Notification, driver → hub (also the name of the hub → driver read).
    pub const PRIVACY_CHANGED: &str = "privacy";
    /// Notification, driver → hub: the camera's events stopped; the hub
    /// subscribes again.
    pub const EVENTS_ENDED: &str = "eventsEnded";
}

/// JSON-RPC error codes.
pub mod codes {
    pub const PARSE_ERROR: i64 = -32700;
    pub const INVALID_REQUEST: i64 = -32600;
    pub const METHOD_NOT_FOUND: i64 = -32601;
    pub const INVALID_PARAMS: i64 = -32602;
    pub const INTERNAL_ERROR: i64 = -32603;
    /// A driver error; `data.kind` says which.
    pub const DRIVER_ERROR: i64 = -32000;
}

// ------------------------------------------------------------------ messages

/// One line of the protocol.
#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    Request { id: Value, method: String, params: Value },
    Notification { method: String, params: Value },
    Response { id: Value, outcome: Result<Value, RpcError> },
}

impl Message {
    pub fn request(id: u64, method: &str, params: Value) -> Self {
        Message::Request {
            id: Value::from(id),
            method: method.into(),
            params,
        }
    }

    pub fn notification(method: &str, params: Value) -> Self {
        Message::Notification {
            method: method.into(),
            params,
        }
    }

    /// Parses one line. The flag is false when the message lacks
    /// `"jsonrpc": "2.0"` (accepted, but the test kit reports it).
    pub fn parse(line: &str) -> Result<(Message, bool), String> {
        let v: Value = serde_json::from_str(line).map_err(|e| format!("not JSON: {e}"))?;
        let Value::Object(mut o) = v else {
            return Err("not a JSON object".into());
        };
        let versioned = o.get("jsonrpc").and_then(Value::as_str) == Some("2.0");
        let params = o.remove("params").unwrap_or(Value::Null);
        let id = o.remove("id");
        if let Some(method) = o.get("method") {
            let method = method.as_str().ok_or("method isn't a string")?.to_string();
            return Ok((
                match id {
                    Some(id) if !id.is_null() => Message::Request { id, method, params },
                    _ => Message::Notification { method, params },
                },
                versioned,
            ));
        }
        let id = id.ok_or("neither a request, a notification nor a response")?;
        let outcome = match (o.remove("result"), o.remove("error")) {
            (_, Some(e)) if !e.is_null() => Err(serde_json::from_value(e).map_err(|e| format!("bad error object: {e}"))?),
            (Some(r), _) => Ok(r),
            _ => return Err("a response needs a result or an error".into()),
        };
        Ok((Message::Response { id, outcome }, versioned))
    }

    /// The message as one line of JSON (no newline).
    pub fn to_line(&self) -> String {
        let v = match self {
            Message::Request { id, method, params } => json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }),
            Message::Notification { method, params } => json!({ "jsonrpc": "2.0", "method": method, "params": params }),
            Message::Response { id, outcome: Ok(result) } => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Message::Response { id, outcome: Err(error) } => json!({ "jsonrpc": "2.0", "id": id, "error": error }),
        };
        v.to_string()
    }
}

// ------------------------------------------------------------------ errors

/// What went wrong, in `error.data.kind`. Maps onto [`DriverError`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    /// The camera refused the username or password.
    AuthFailed,
    /// The camera didn't answer.
    Offline,
    /// The camera (or the driver) can't do this.
    Unsupported,
    /// A setting or option the driver can't use.
    InvalidSetting,
    /// The driver has no camera with this handle: the hub restores it again.
    UnknownCamera,
    Other,
}

impl ErrorKind {
    pub const ALL: [ErrorKind; 6] = [
        ErrorKind::AuthFailed,
        ErrorKind::Offline,
        ErrorKind::Unsupported,
        ErrorKind::InvalidSetting,
        ErrorKind::UnknownCamera,
        ErrorKind::Other,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            ErrorKind::AuthFailed => "auth_failed",
            ErrorKind::Offline => "offline",
            ErrorKind::Unsupported => "unsupported",
            ErrorKind::InvalidSetting => "invalid_setting",
            ErrorKind::UnknownCamera => "unknown_camera",
            ErrorKind::Other => "other",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.as_str() == s)
    }
}

/// A JSON-RPC error object.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl RpcError {
    pub fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }

    /// A driver error of `kind`.
    pub fn driver(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            code: codes::DRIVER_ERROR,
            message: message.into(),
            data: Some(json!({ "kind": kind.as_str() })),
        }
    }

    pub fn method_not_found(method: &str) -> Self {
        Self::new(codes::METHOD_NOT_FOUND, format!("method not found: {method}"))
    }

    pub fn invalid_params(message: impl fmt::Display) -> Self {
        Self::new(codes::INVALID_PARAMS, format!("invalid params: {message}"))
    }

    pub fn unknown_camera(camera: &str) -> Self {
        Self::driver(ErrorKind::UnknownCamera, format!("no camera {camera}"))
    }

    /// `data.kind`, or `unsupported` for "method not found".
    pub fn kind(&self) -> Option<ErrorKind> {
        if self.code == codes::METHOD_NOT_FOUND {
            return Some(ErrorKind::Unsupported);
        }
        self.data.as_ref()?.get("kind")?.as_str().and_then(ErrorKind::parse)
    }

    pub fn from_driver_error(e: &DriverError) -> Self {
        match e {
            DriverError::AuthFailed => Self::driver(ErrorKind::AuthFailed, e.to_string()),
            // The protocol has no kind for it: a refused login, as the hub
            // treats it (not tried again until the password changes).
            DriverError::LockedOut(_) => Self::driver(ErrorKind::AuthFailed, e.to_string()),
            DriverError::Offline(m) => Self::driver(ErrorKind::Offline, m.clone()),
            DriverError::Unsupported(m) => Self::driver(ErrorKind::Unsupported, m.clone()),
            DriverError::InvalidSetting(m) => Self::driver(ErrorKind::InvalidSetting, m.clone()),
            DriverError::Other(m) => Self::driver(ErrorKind::Other, m.clone()),
            DriverError::SettingChanged => Self::driver(ErrorKind::Other, e.to_string()),
            // The protocol has no channel listing yet: an external driver
            // adds a device with several cameras one `extra.channel` at a time.
            DriverError::ChooseChannel(_) => Self::driver(ErrorKind::Unsupported, e.to_string()),
            // Built-in drivers only (ADR 0060): the protocol has no kind for it.
            DriverError::MakerCloud { .. } => Self::driver(ErrorKind::Other, e.to_string()),
            // Built-in drivers only (ADR 0062): HomeKit's pairing.
            DriverError::PairedElsewhere => Self::driver(ErrorKind::Unsupported, e.to_string()),
        }
    }

    /// The hub's view of this error. `unknown_camera` becomes `Offline`
    /// (the hub restores the camera and the next call works).
    pub fn to_driver_error(&self) -> DriverError {
        let m = self.message.clone();
        match self.kind() {
            Some(ErrorKind::AuthFailed) => DriverError::AuthFailed,
            Some(ErrorKind::Offline) | Some(ErrorKind::UnknownCamera) => DriverError::Offline(m),
            Some(ErrorKind::Unsupported) => DriverError::Unsupported(m),
            Some(ErrorKind::InvalidSetting) => DriverError::InvalidSetting(m),
            Some(ErrorKind::Other) | None => DriverError::Other(m),
        }
    }
}

impl fmt::Display for RpcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.kind() {
            Some(k) if self.code == codes::DRIVER_ERROR => write!(f, "{} ({})", self.message, k.as_str()),
            _ => write!(f, "{} ({})", self.message, self.code),
        }
    }
}

impl std::error::Error for RpcError {}

impl From<DriverError> for RpcError {
    fn from(e: DriverError) -> Self {
        Self::from_driver_error(&e)
    }
}

// ------------------------------------------------------------------ params and results

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InitializeParams {
    pub protocol: u32,
    /// e.g. `camstead-hub 0.1.0`.
    pub hub: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InitializeResult {
    pub protocol: u32,
    /// Stored with each camera: lowercase letters, digits, `-` and `_`.
    pub brand: String,
    /// Shown to people, e.g. "Acme cameras".
    pub name: String,
    /// A TCP port only this brand's cameras open: the hub scans for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discovery_port: Option<u16>,
    /// The driver's own version, for logs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

/// Whether a brand id is one the hub accepts.
pub fn valid_brand(brand: &str) -> bool {
    let b = brand.as_bytes();
    (2..=32).contains(&b.len())
        && b[0].is_ascii_lowercase()
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-' || *c == b'_')
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredCamera {
    pub host: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiscoverResult {
    pub devices: Vec<DiscoveredCamera>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProbeParams {
    pub host: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProbeResult {
    /// The address is this brand's camera.
    #[serde(rename = "match")]
    pub matches: bool,
}

/// `connect`: the camera the user is adding. `camera` is the handle the hub
/// chose; every later call names it.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectParams {
    pub camera: String,
    pub host: String,
    pub username: String,
    pub password: String,
    /// What the user typed beyond the address (`mainUrl`, `subUrl`).
    #[serde(default)]
    pub options: Value,
}

impl fmt::Debug for ConnectParams {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConnectParams")
            .field("camera", &self.camera)
            .field("host", &self.host)
            .field("username", &self.username)
            .field("password", &"<redacted>")
            .field("options", &self.options)
            .finish()
    }
}

/// `restore`: a camera added earlier, after the hub or the driver started.
/// Answer without contacting the camera.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreParams {
    pub camera: String,
    pub host: String,
    pub username: String,
    pub password: String,
    /// What `connect` returned in `extra`.
    #[serde(default)]
    pub extra: Value,
}

impl fmt::Debug for RestoreParams {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RestoreParams")
            .field("camera", &self.camera)
            .field("host", &self.host)
            .field("username", &self.username)
            .field("password", &"<redacted>")
            .field("extra", &self.extra)
            .finish()
    }
}

/// What a driver learns about a camera when it connects (the hub's
/// `DriverInfo`). `capabilities` and `streams` have the shapes of
/// `contracts/hub-api.md`; missing capability fields are false.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CameraInfo {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub firmware: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub serial: Option<String>,
    #[serde(default, deserialize_with = "lenient_capabilities")]
    pub capabilities: Capabilities,
    #[serde(deserialize_with = "lenient_streams")]
    pub streams: Vec<StreamInfo>,
    /// Anything the driver needs to restore the camera later (given back in
    /// `restore`). No passwords: the hub passes those itself.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub extra: Value,
    /// The camera accepted its factory login (its default user with an
    /// empty password, as after a factory reset): how the hub proves a reset
    /// when someone takes over a camera another home claims. Only say so
    /// when the login given was exactly that.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub factory_login: bool,
}

fn lenient_capabilities<'de, D: Deserializer<'de>>(d: D) -> Result<Capabilities, D::Error> {
    capabilities_from(Value::deserialize(d)?).map_err(D::Error::custom)
}

fn lenient_streams<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<StreamInfo>, D::Error> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Desc {
        id: StreamId,
        #[serde(default = "h264")]
        codec: String,
        #[serde(default)]
        width: u32,
        #[serde(default)]
        height: u32,
        #[serde(default)]
        fps: u32,
        #[serde(default)]
        bitrate_kbps: u32,
    }
    fn h264() -> String {
        "h264".into()
    }
    let descs = Vec::<Desc>::deserialize(d)?;
    Ok(descs
        .into_iter()
        .map(|s| StreamInfo {
            id: s.id,
            codec: s.codec,
            width: s.width,
            height: s.height,
            fps: s.fps,
            bitrate_kbps: s.bitrate_kbps,
        })
        .collect())
}

/// Capabilities from a driver's JSON: missing fields are false (or none),
/// unknown detection kinds are dropped.
pub fn capabilities_from(v: Value) -> Result<Capabilities, serde_json::Error> {
    let mut base = serde_json::to_value(Capabilities::default())?;
    match v {
        Value::Null => {}
        Value::Object(given) => {
            let b = base.as_object_mut().expect("an object");
            for (k, v) in given {
                let v = match (k.as_str(), v) {
                    ("detections", Value::Array(kinds)) => Value::Array(
                        kinds
                            .into_iter()
                            .filter(|k| k.as_str().and_then(Detection::parse).is_some())
                            .collect(),
                    ),
                    ("ptz", Value::Object(p)) => {
                        let mut ptz = json!({ "pan": false, "tilt": false, "zoom": false, "presets": false });
                        ptz.as_object_mut().expect("an object").extend(p);
                        ptz
                    }
                    (_, v) => v,
                };
                b.insert(k, v);
            }
        }
        _ => return Err(serde_json::Error::custom("capabilities must be an object")),
    }
    serde_json::from_value(base)
}

/// `{camera}`: privacy, light, subscribe, close.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CameraParams {
    pub camera: String,
}

/// `{camera, stream}`: streamSource, snapshot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StreamParams {
    pub camera: String,
    pub stream: StreamId,
}

/// Where the hub pulls a stream from. No credentials in the URL; absent
/// (or empty) `username`/`password` mean the camera's own.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamSourceResult {
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
}

impl fmt::Debug for StreamSourceResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StreamSourceResult")
            .field("url", &self.url)
            .field("username", &self.username)
            .field("password", &self.password.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapshotResult {
    /// The JPEG, base64 (standard alphabet, padded).
    pub jpeg: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PtzParams {
    pub camera: String,
    /// The hub's `PtzRequest`: `{"action":"move","direction":"left","speed":5}`,
    /// `{"action":"stop"}` or `{"action":"preset","preset":1}`.
    pub request: PtzRequest,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SirenParams {
    pub camera: String,
    pub on: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_seconds: Option<u32>,
}

/// `setPrivacy` params, the `privacy` result and the `privacy` notification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PrivacyParams {
    pub camera: String,
    pub on: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct OnResult {
    pub on: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetLightParams {
    pub camera: String,
    #[serde(flatten)]
    pub request: LightRequest,
}

/// The `event` notification: every detection active now (empty = clear).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EventParams {
    pub camera: String,
    pub detections: Vec<String>,
}

impl EventParams {
    pub fn new(camera: &str, active: &BTreeSet<Detection>) -> Self {
        Self {
            camera: camera.into(),
            detections: active.iter().map(|d| d.as_str().to_string()).collect(),
        }
    }

    /// The known kinds, and the names the hub doesn't know.
    pub fn parse(&self) -> (BTreeSet<Detection>, Vec<&str>) {
        let mut known = BTreeSet::new();
        let mut unknown = Vec::new();
        for d in &self.detections {
            match Detection::parse(d) {
                Some(k) => {
                    known.insert(k);
                }
                None => unknown.push(d.as_str()),
            }
        }
        (known, unknown)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EventsEndedParams {
    pub camera: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// An empty object: what methods with nothing to say answer.
pub fn empty() -> Value {
    json!({})
}

// ------------------------------------------------------------------ framing

/// One line read from the other side.
#[derive(Debug, PartialEq, Eq)]
pub enum Line {
    Text(String),
    /// Longer than the limit: skipped up to its newline.
    TooLong,
    Eof,
}

/// Reads one `\n`-terminated line (a trailing `\r` is dropped), never
/// holding more than `max` bytes of it.
pub async fn read_line<R: AsyncBufRead + Unpin>(r: &mut R, max: usize) -> std::io::Result<Line> {
    let mut buf = Vec::new();
    let mut too_long = false;
    let mut any = false;
    loop {
        let avail = r.fill_buf().await?;
        if avail.is_empty() {
            if !any {
                return Ok(Line::Eof);
            }
            break;
        }
        any = true;
        let (chunk, done) = match avail.iter().position(|&b| b == b'\n') {
            Some(i) => (&avail[..i], Some(i + 1)),
            None => (avail, None),
        };
        if !too_long {
            if buf.len() + chunk.len() > max {
                too_long = true;
                buf = Vec::new();
            } else {
                buf.extend_from_slice(chunk);
            }
        }
        let used = done.unwrap_or(avail.len());
        r.consume(used);
        if done.is_some() {
            break;
        }
    }
    if too_long {
        return Ok(Line::TooLong);
    }
    if buf.last() == Some(&b'\r') {
        buf.pop();
    }
    Ok(Line::Text(String::from_utf8_lossy(&buf).into_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_round_trip_through_lines() {
        let msgs = [
            Message::request(7, methods::PROBE, json!({ "host": "10.0.0.2" })),
            Message::notification(methods::EVENT, json!({ "camera": "c1", "detections": ["motion"] })),
            Message::Response {
                id: json!(7),
                outcome: Ok(json!({ "match": true })),
            },
            Message::Response {
                id: json!(8),
                outcome: Err(RpcError::driver(ErrorKind::AuthFailed, "wrong password")),
            },
        ];
        for m in msgs {
            let line = m.to_line();
            assert!(!line.contains('\n'));
            assert_eq!(Message::parse(&line).unwrap(), (m, true));
        }
    }

    #[test]
    fn parsing_tells_requests_notifications_and_responses_apart() {
        let (m, versioned) = Message::parse(r#"{"id":1,"method":"discover"}"#).unwrap();
        assert!(!versioned, "no jsonrpc field");
        assert_eq!(
            m,
            Message::Request {
                id: json!(1),
                method: "discover".into(),
                params: Value::Null
            }
        );
        // A null id is a notification.
        let (m, _) = Message::parse(r#"{"jsonrpc":"2.0","id":null,"method":"event","params":{}}"#).unwrap();
        assert!(matches!(m, Message::Notification { .. }));
        for bad in [
            "",
            "[1]",
            "nope",
            r#"{"jsonrpc":"2.0"}"#,
            r#"{"id":1}"#,
            r#"{"id":1,"error":{"code":"x"}}"#,
        ] {
            assert!(Message::parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn error_kinds_map_to_driver_errors_and_back() {
        let cases = [
            (DriverError::AuthFailed, "auth_failed"),
            (DriverError::Offline("no answer".into()), "offline"),
            (DriverError::Unsupported("no siren".into()), "unsupported"),
            (DriverError::InvalidSetting("bad url".into()), "invalid_setting"),
            (DriverError::Other("boom".into()), "other"),
        ];
        for (e, kind) in cases {
            let rpc = RpcError::from_driver_error(&e);
            assert_eq!(rpc.code, codes::DRIVER_ERROR);
            assert_eq!(rpc.data, Some(json!({ "kind": kind })));
            assert_eq!(rpc.to_driver_error(), e, "{kind}");
        }
        // Method not found is unsupported; a missing or unknown kind is other.
        assert!(matches!(
            RpcError::method_not_found("light").to_driver_error(),
            DriverError::Unsupported(_)
        ));
        assert_eq!(RpcError::new(-32000, "odd").to_driver_error(), DriverError::Other("odd".into()));
        let weird = RpcError {
            code: -32000,
            message: "odd".into(),
            data: Some(json!({ "kind": "exploded" })),
        };
        assert_eq!(weird.to_driver_error(), DriverError::Other("odd".into()));
        // The hub restores a camera the driver forgot; the caller sees offline.
        assert!(matches!(RpcError::unknown_camera("c1").to_driver_error(), DriverError::Offline(_)));
        assert_eq!(RpcError::unknown_camera("c1").kind(), Some(ErrorKind::UnknownCamera));
    }

    #[test]
    fn camera_info_fills_what_a_driver_leaves_out() {
        let info: CameraInfo = serde_json::from_value(json!({
            "name": "Gate",
            "capabilities": { "snapshot": true, "ptz": { "pan": true }, "detections": ["motion", "package"] },
            "streams": [{ "id": "sub", "width": 640, "height": 360 }]
        }))
        .unwrap();
        assert!(info.capabilities.snapshot && !info.capabilities.siren);
        let ptz = info.capabilities.ptz.unwrap();
        assert!(ptz.pan && !ptz.tilt && !ptz.zoom);
        assert_eq!(
            info.capabilities.detections,
            vec![Detection::Motion],
            "package isn't a kind the hub knows"
        );
        assert_eq!(info.streams[0].codec, "h264");
        assert_eq!(info.extra, Value::Null);
        // No capabilities at all: a camera that only streams.
        let bare: CameraInfo = serde_json::from_value(json!({ "name": "x", "streams": [{ "id": "main" }] })).unwrap();
        assert_eq!(bare.capabilities, Capabilities::default());
        assert!(serde_json::from_value::<CameraInfo>(json!({ "name": "x", "capabilities": [], "streams": [] })).is_err());
        assert!(serde_json::from_value::<CameraInfo>(json!({ "name": "x", "streams": [{ "id": "hd" }] })).is_err());
    }

    #[test]
    fn events_keep_known_kinds() {
        let ev = EventParams {
            camera: "c".into(),
            detections: vec!["person".into(), "package".into(), "motion".into()],
        };
        let (known, unknown) = ev.parse();
        assert_eq!(known, BTreeSet::from([Detection::Motion, Detection::Person]));
        assert_eq!(unknown, vec!["package"]);
        assert_eq!(
            EventParams::new("c", &known).detections,
            vec!["motion".to_string(), "person".to_string()]
        );
    }

    #[test]
    fn brands() {
        for ok in ["acme", "sample-python", "tapo_c200", "a1"] {
            assert!(valid_brand(ok), "{ok}");
        }
        for bad in ["", "a", "Acme", "1acme", "ac me", "acme!", &"a".repeat(33)] {
            assert!(!valid_brand(bad), "{bad}");
        }
    }

    #[test]
    fn secrets_stay_out_of_debug() {
        let c = ConnectParams {
            camera: "c".into(),
            host: "h".into(),
            username: "admin".into(),
            password: "hunter2".into(),
            options: Value::Null,
        };
        let r = RestoreParams {
            camera: "c".into(),
            host: "h".into(),
            username: "admin".into(),
            password: "hunter2".into(),
            extra: Value::Null,
        };
        let s = StreamSourceResult {
            url: "rtsp://h/s".into(),
            username: None,
            password: Some("hunter2".into()),
        };
        for dbg in [format!("{c:?}"), format!("{r:?}"), format!("{s:?}")] {
            assert!(!dbg.contains("hunter2"), "{dbg}");
        }
    }

    #[tokio::test]
    async fn lines_are_bounded_and_split_on_newlines() {
        let input: &[u8] = b"{\"a\":1}\r\n\nxxxxxxxxxxxxxxxxxxxx\nlast";
        let mut r = tokio::io::BufReader::with_capacity(4, input);
        assert_eq!(read_line(&mut r, 10).await.unwrap(), Line::Text("{\"a\":1}".into()));
        assert_eq!(read_line(&mut r, 10).await.unwrap(), Line::Text(String::new()));
        assert_eq!(read_line(&mut r, 10).await.unwrap(), Line::TooLong);
        assert_eq!(read_line(&mut r, 10).await.unwrap(), Line::Text("last".into()));
        assert_eq!(read_line(&mut r, 10).await.unwrap(), Line::Eof);
    }
}
