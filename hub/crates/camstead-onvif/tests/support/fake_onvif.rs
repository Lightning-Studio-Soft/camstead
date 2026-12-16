//! A fake ONVIF camera (ADR 0051): a small SOAP server that checks each
//! call's login (WS-Security signed on its own clock, an hour ahead, and
//! HTTP Digest when asked) and answers in the shapes of ONVIF's specs:
//! Media 1 and 2, encoder options and the switch, PTZ presets and the home
//! position, events through a pull point. Shared by `tests/fake_camera.rs`
//! and `examples/fake_onvif_camera.rs` (the hub QA in
//! `docs/qa/2026-10-18-onvif-v2`). Nothing comes from a real camera.
#![allow(dead_code)]

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use camstead_onvif::snapshot::{Challenge, digest_authorization_for, parse_challenge};
use chrono::{TimeDelta, Utc};

pub const USER: &str = "camstead";
pub const PASSWORD: &str = "fake-camera-pw";

/// How the fake camera behaves.
#[derive(Default, Clone)]
pub struct Kind {
    /// Wants HTTP Digest on every call that needs a login (as well as the
    /// token: Hikvision's "Digest&ws-username token").
    pub digest: bool,
    /// Refuses every login.
    pub refuse: bool,
    /// H.265 on both encoders, behind Media 2 (Media 1 lists H.264 only on
    /// a smaller profile, as most do).
    pub h265: bool,
    /// Where its streams are (`rtsp://127.0.0.1:8564`: `/main`, `/sub`);
    /// none: a port nothing listens on.
    pub rtsp: Option<String>,
    /// A pull with nothing to say waits for news, up to its timeout, as a
    /// camera does (tests answer at once).
    pub hold_pulls: bool,
    /// Serves a JPEG at `/cgi-bin/snapshot.cgi` (query login or HTTP Basic),
    /// while `GetSnapshotUri` still faults: a brand preset's picture address.
    pub preset_picture: bool,
    /// Refuses the login at `/cgi-bin/snapshot.cgi` (`401`).
    pub refuse_picture: bool,
}

pub const PRESET_JPEG: &[u8] = b"\xff\xd8\xff\xe0 fake preset jpeg \xff\xd9";

pub struct Cam {
    pub kind: Kind,
    base: Mutex<String>,
    /// Encoder token → its codec.
    codecs: Mutex<Vec<(String, String)>>,
    pub presets: Mutex<Vec<(String, String)>>,
    next_preset: AtomicUsize,
    pulls: Mutex<VecDeque<String>>,
    news: tokio::sync::Notify,
    calls: Mutex<Vec<String>>,
    pub sets: Mutex<Vec<String>>,
    pub refusals: AtomicUsize,
    /// Digest answers that were wrong (a challenge to no answer is fine).
    pub bad_digests: AtomicUsize,
    /// Requests to `/cgi-bin/snapshot.cgi`.
    pub pictures: AtomicUsize,
    /// Refused logins at `/cgi-bin/snapshot.cgi`.
    pub picture_refusals: AtomicUsize,
}

fn envelope(body: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><env:Envelope xmlns:env=\"http://www.w3.org/2003/05/soap-envelope\" \
         xmlns:tt=\"http://www.onvif.org/ver10/schema\" xmlns:tds=\"http://www.onvif.org/ver10/device/wsdl\" \
         xmlns:trt=\"http://www.onvif.org/ver10/media/wsdl\" xmlns:tr2=\"http://www.onvif.org/ver20/media/wsdl\" \
         xmlns:tptz=\"http://www.onvif.org/ver20/ptz/wsdl\" xmlns:tev=\"http://www.onvif.org/ver10/events/wsdl\" \
         xmlns:wsnt=\"http://docs.oasis-open.org/wsn/b-2\" xmlns:wsa5=\"http://www.w3.org/2005/08/addressing\" \
         xmlns:wstop=\"http://docs.oasis-open.org/wsn/t-1\" xmlns:tns1=\"http://www.onvif.org/ver10/topics\">\
         <env:Body>{body}</env:Body></env:Envelope>"
    )
}

fn fault(code: &str, reason: &str) -> String {
    envelope(&format!(
        "<env:Fault><env:Code><env:Value>env:Sender</env:Value><env:Subcode><env:Value>{code}</env:Value></env:Subcode></env:Code>\
         <env:Reason><env:Text xml:lang=\"en\">{reason}</env:Text></env:Reason></env:Fault>"
    ))
}

/// The camera's clock: an hour ahead of ours (tokens must be signed with it).
fn camera_now() -> chrono::DateTime<Utc> {
    Utc::now() + TimeDelta::hours(1)
}

fn operation(body: &str) -> String {
    body.split_once("Body><")
        .and_then(|(_, rest)| rest.split([' ', '>', '/']).next())
        .map(|op| op.rsplit_once(':').map_or(op, |(_, l)| l).to_string())
        .unwrap_or_default()
}

fn between<'a>(s: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let i = s.find(start)? + start.len();
    let j = s[i..].find(end)? + i;
    Some(&s[i..j])
}

/// The token's digest checks out, signed within a minute of the camera's clock.
fn token_ok(body: &str) -> bool {
    let (Some(user), Some(digest), Some(nonce), Some(created)) = (
        between(body, "<wsse:Username>", "</wsse:Username>"),
        between(body, "#PasswordDigest\">", "</wsse:Password>"),
        between(body, "#Base64Binary\">", "</wsse:Nonce>"),
        between(body, "<wsu:Created>", "</wsu:Created>"),
    ) else {
        return false;
    };
    let Ok(nonce) = base64::engine::general_purpose::STANDARD.decode(nonce) else {
        return false;
    };
    let Ok(at) = chrono::DateTime::parse_from_rfc3339(created) else {
        return false;
    };
    user == USER
        && digest == camstead_onvif::soap::password_digest(&nonce, created, PASSWORD)
        && (at.with_timezone(&Utc) - camera_now()).num_seconds().abs() < 60
}

fn challenge() -> Challenge {
    parse_challenge(r#"Digest realm="fake", nonce="n0nce", qop="auth""#).unwrap()
}

/// The `Authorization: Digest` header is right for a POST to `uri`.
fn digest_ok(headers: &HeaderMap, uri: &str) -> bool {
    let Some(h) = headers.get("authorization").and_then(|v| v.to_str().ok()) else {
        return false;
    };
    let ended = format!("{h},");
    let field = |k: &str| between(h, &format!("{k}=\""), "\"").or_else(|| between(&ended, &format!("{k}="), ","));
    let (Some(cnonce), Some(nc), Some(response)) = (field("cnonce"), field("nc"), field("response")) else {
        return false;
    };
    let Ok(nc) = u32::from_str_radix(nc.trim(), 16) else { return false };
    let want = digest_authorization_for(&challenge(), "POST", USER, PASSWORD, uri, cnonce, nc).unwrap();
    want.contains(&format!("response=\"{response}\""))
}

impl Cam {
    pub fn new(kind: Kind) -> Arc<Self> {
        let codecs = if kind.h265 {
            vec![("enc_main".into(), "H265".into()), ("enc_sub".into(), "H265".into())]
        } else {
            vec![("enc_main".into(), "H264".into()), ("enc_sub".into(), "H264".into())]
        };
        Arc::new(Self {
            kind,
            base: Mutex::new(String::new()),
            codecs: Mutex::new(codecs),
            presets: Mutex::new(vec![("1".into(), "Gate".into()), ("Preset_A".into(), "Drive".into())]),
            next_preset: AtomicUsize::new(10),
            pulls: Mutex::new(VecDeque::new()),
            news: tokio::sync::Notify::new(),
            calls: Mutex::new(Vec::new()),
            sets: Mutex::new(Vec::new()),
            refusals: AtomicUsize::new(0),
            bad_digests: AtomicUsize::new(0),
            pictures: AtomicUsize::new(0),
            picture_refusals: AtomicUsize::new(0),
        })
    }

    pub fn codec(&self, token: &str) -> String {
        self.codecs
            .lock()
            .unwrap()
            .iter()
            .find(|(t, _)| t == token)
            .map(|(_, c)| c.clone())
            .unwrap_or_default()
    }

    pub fn calls(&self, op: &str) -> usize {
        self.calls.lock().unwrap().iter().filter(|c| *c == op).count()
    }

    fn answer(&self, path: &str, op: &str, body: &str) -> String {
        let base = self.base.lock().unwrap().clone();
        let svc = |p: &str| format!("{base}/onvif/{p}");
        match op {
            // `0` unless FAKE_ONVIF_SERIAL says (whole-app journeys: one each).
            "GetDeviceInformation" => envelope(&format!(
                "<tds:GetDeviceInformationResponse><tds:Manufacturer>FAKECAM</tds:Manufacturer><tds:Model>FC-1</tds:Model>\
                 <tds:FirmwareVersion>1.0</tds:FirmwareVersion><tds:SerialNumber>{serial}</tds:SerialNumber><tds:HardwareId>x</tds:HardwareId>\
                 </tds:GetDeviceInformationResponse>",
                serial = std::env::var("FAKE_ONVIF_SERIAL").unwrap_or_else(|_| "0".into()),
            )),
            "GetCapabilities" => envelope(&format!(
                "<tds:GetCapabilitiesResponse><tds:Capabilities><tt:Events><tt:XAddr>{}</tt:XAddr><tt:WSPullPointSupport>false</tt:WSPullPointSupport></tt:Events>\
                 <tt:Media><tt:XAddr>{}</tt:XAddr></tt:Media><tt:PTZ><tt:XAddr>{}</tt:XAddr></tt:PTZ></tds:Capabilities></tds:GetCapabilitiesResponse>",
                svc("events"),
                svc("media"),
                svc("ptz")
            )),
            "GetServices" if self.kind.h265 => envelope(&format!(
                "<tds:GetServicesResponse><tds:Service><tds:Namespace>http://www.onvif.org/ver20/media/wsdl</tds:Namespace><tds:XAddr>{}</tds:XAddr></tds:Service></tds:GetServicesResponse>",
                svc("media2")
            )),
            "GetServices" => envelope("<tds:GetServicesResponse/>"),
            "GetProfiles" if path.ends_with("media2") => envelope(&format!(
                "<tr2:GetProfilesResponse>{}{}</tr2:GetProfilesResponse>",
                self.profile_v2("main", "enc_main", 2560, 1440),
                self.profile_v2("sub", "enc_sub", 640, 360)
            )),
            "GetProfiles" => {
                // Media 1 lists H.264 only: an H.265 camera shows its sub stream here.
                let main = if self.codec("enc_main") == "H264" {
                    self.profile_v1("main", "enc_main", 1920, 1080)
                } else {
                    String::new()
                };
                envelope(&format!(
                    "<trt:GetProfilesResponse>{main}{}</trt:GetProfilesResponse>",
                    self.profile_v1("sub", "enc_sub", 640, 360)
                ))
            }
            "GetStreamUri" => {
                let token = between(body, "<ProfileToken>", "</ProfileToken>").unwrap_or("");
                // With the login in it, as some cameras do (the driver drops it).
                let base = self.kind.rtsp.as_deref().unwrap_or("rtsp://127.0.0.1:1");
                let at = base.replacen("rtsp://", &format!("rtsp://{USER}:{PASSWORD}@"), 1);
                envelope(&format!(
                    "<trt:GetStreamUriResponse><trt:MediaUri><tt:Uri>{at}/{token}</tt:Uri></trt:MediaUri></trt:GetStreamUriResponse>"
                ))
            }
            "GetSnapshotUri" => fault("ter:ActionNotSupported", "no snapshots"),
            "GetVideoEncoderConfigurationOptions" => envelope(
                include_str!("../fixtures/media2_encoder_options.xml")
                    .split_once("<env:Body>")
                    .unwrap()
                    .1
                    .split_once("</env:Body>")
                    .unwrap()
                    .0,
            ),
            "SetVideoEncoderConfiguration" => {
                let token = between(body, "<Configuration token=\"", "\"").unwrap_or("").to_string();
                let codec = between(body, "<tt:Encoding>", "</tt:Encoding>").unwrap_or("").to_string();
                self.sets.lock().unwrap().push(body.to_string());
                for (t, c) in self.codecs.lock().unwrap().iter_mut() {
                    if *t == token {
                        *c = codec.clone();
                    }
                }
                envelope("<tr2:SetVideoEncoderConfigurationResponse/>")
            }
            "GetNodes" => envelope(
                "<tptz:GetNodesResponse><tptz:PTZNode token=\"node\"><tt:SupportedPTZSpaces><tt:ContinuousPanTiltVelocitySpace><tt:URI>x</tt:URI></tt:ContinuousPanTiltVelocitySpace>\
                 </tt:SupportedPTZSpaces><tt:MaximumNumberOfPresets>8</tt:MaximumNumberOfPresets><tt:HomeSupported>true</tt:HomeSupported></tptz:PTZNode></tptz:GetNodesResponse>",
            ),
            "GetPresets" => {
                let list: String = self
                    .presets
                    .lock()
                    .unwrap()
                    .iter()
                    .map(|(t, n)| format!("<tptz:Preset token=\"{t}\"><tt:Name>{n}</tt:Name><tt:PTZPosition><tt:PanTilt x=\"0\" y=\"0\"/></tt:PTZPosition></tptz:Preset>"))
                    .collect();
                envelope(&format!("<tptz:GetPresetsResponse>{list}</tptz:GetPresetsResponse>"))
            }
            "SetPreset" => {
                let name = between(body, "<PresetName>", "</PresetName>").unwrap_or("").to_string();
                let token = match between(body, "<PresetToken>", "</PresetToken>") {
                    Some(t) => t.to_string(),
                    None => format!("Preset_{}", self.next_preset.fetch_add(1, Ordering::SeqCst)),
                };
                let mut presets = self.presets.lock().unwrap();
                match presets.iter_mut().find(|(t, _)| *t == token) {
                    Some(p) => p.1 = name,
                    None => presets.push((token.clone(), name)),
                }
                envelope(&format!(
                    "<tptz:SetPresetResponse><tptz:PresetToken>{token}</tptz:PresetToken></tptz:SetPresetResponse>"
                ))
            }
            "RemovePreset" => {
                let token = between(body, "<PresetToken>", "</PresetToken>").unwrap_or("").to_string();
                self.presets.lock().unwrap().retain(|(t, _)| *t != token);
                envelope("<tptz:RemovePresetResponse/>")
            }
            "GotoPreset" | "GotoHomePosition" | "SetHomePosition" | "ContinuousMove" | "Stop" => {
                self.sets.lock().unwrap().push(body.to_string());
                envelope(&format!("<tptz:{op}Response/>"))
            }
            "GetStatus" => envelope(
                "<tptz:GetStatusResponse><tptz:PTZStatus><tt:MoveStatus><tt:PanTilt>IDLE</tt:PanTilt><tt:Zoom>IDLE</tt:Zoom></tt:MoveStatus></tptz:PTZStatus></tptz:GetStatusResponse>",
            ),
            "GetEventProperties" => envelope(
                include_str!("../fixtures/tapo_event_properties.xml")
                    .split_once("<env:Body>")
                    .unwrap()
                    .1
                    .split_once("</env:Body>")
                    .unwrap()
                    .0,
            ),
            "CreatePullPointSubscription" => envelope(&format!(
                "<tev:CreatePullPointSubscriptionResponse><tev:SubscriptionReference><wsa5:Address>{}</wsa5:Address></tev:SubscriptionReference>\
                 <wsnt:CurrentTime>2026-10-18T12:00:00Z</wsnt:CurrentTime><wsnt:TerminationTime>2026-10-18T12:01:00Z</wsnt:TerminationTime></tev:CreatePullPointSubscriptionResponse>",
                svc("pull?Idx=1")
            )),
            "PullMessages" => {
                let next = self.pulls.lock().unwrap().pop_front().unwrap_or_default();
                envelope(&format!(
                    "<tev:PullMessagesResponse><tev:CurrentTime>2026-10-18T12:00:00Z</tev:CurrentTime><tev:TerminationTime>2026-10-18T12:01:00Z</tev:TerminationTime>{next}</tev:PullMessagesResponse>"
                ))
            }
            "Renew" => {
                envelope("<wsnt:RenewResponse><wsnt:TerminationTime>2026-10-18T12:01:00Z</wsnt:TerminationTime></wsnt:RenewResponse>")
            }
            "Unsubscribe" => envelope("<wsnt:UnsubscribeResponse/>"),
            _ => fault("ter:ActionNotSupported", "not here"),
        }
    }

    fn profile_v1(&self, token: &str, enc: &str, w: u32, h: u32) -> String {
        format!(
            "<trt:Profiles token=\"{token}\" fixed=\"true\"><tt:Name>{token}</tt:Name>\
             <tt:VideoEncoderConfiguration token=\"{enc}\"><tt:Name>{enc}</tt:Name><tt:UseCount>1</tt:UseCount><tt:Encoding>H264</tt:Encoding>\
             <tt:Resolution><tt:Width>{w}</tt:Width><tt:Height>{h}</tt:Height></tt:Resolution><tt:Quality>3</tt:Quality>\
             <tt:RateControl><tt:FrameRateLimit>20</tt:FrameRateLimit><tt:EncodingInterval>1</tt:EncodingInterval><tt:BitrateLimit>2048</tt:BitrateLimit></tt:RateControl>\
             <tt:H264><tt:GovLength>40</tt:GovLength><tt:H264Profile>Main</tt:H264Profile></tt:H264><tt:SessionTimeout>PT60S</tt:SessionTimeout></tt:VideoEncoderConfiguration>\
             <tt:PTZConfiguration token=\"ptz\"><tt:Name>ptz</tt:Name></tt:PTZConfiguration></trt:Profiles>"
        )
    }

    fn profile_v2(&self, token: &str, enc: &str, w: u32, h: u32) -> String {
        format!(
            "<tr2:Profiles token=\"{token}\" fixed=\"true\"><tr2:Name>{token}</tr2:Name><tr2:Configurations>\
             <tr2:VideoEncoder token=\"{enc}\" GovLength=\"40\" Profile=\"Main\"><tt:Name>{enc}</tt:Name><tt:UseCount>1</tt:UseCount>\
             <tt:Encoding>{}</tt:Encoding><tt:Resolution><tt:Width>{w}</tt:Width><tt:Height>{h}</tt:Height></tt:Resolution>\
             <tt:RateControl ConstantBitRate=\"false\"><tt:FrameRateLimit>20</tt:FrameRateLimit><tt:BitrateLimit>2048</tt:BitrateLimit></tt:RateControl>\
             <tt:Quality>3</tt:Quality></tr2:VideoEncoder><tr2:PTZ token=\"ptz\"><tt:Name>ptz</tt:Name></tr2:PTZ></tr2:Configurations></tr2:Profiles>",
            self.codec(enc)
        )
    }
}

async fn soap(
    State(cam): State<Arc<Cam>>,
    axum::extract::Path(path): axum::extract::Path<String>,
    uri: axum::http::Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let body = String::from_utf8_lossy(&body).to_string();
    let op = operation(&body);
    cam.calls.lock().unwrap().push(op.clone());
    let xml = |status: StatusCode, text: String| (status, [("content-type", "application/soap+xml")], text).into_response();
    if op == "GetSystemDateAndTime" {
        let t = camera_now();
        use chrono::{Datelike, Timelike};
        return xml(
            StatusCode::OK,
            envelope(&format!(
                "<tds:GetSystemDateAndTimeResponse><tds:SystemDateAndTime><tt:UTCDateTime><tt:Time><tt:Hour>{}</tt:Hour><tt:Minute>{}</tt:Minute><tt:Second>{}</tt:Second></tt:Time>\
                 <tt:Date><tt:Year>{}</tt:Year><tt:Month>{}</tt:Month><tt:Day>{}</tt:Day></tt:Date></tt:UTCDateTime></tds:SystemDateAndTime></tds:GetSystemDateAndTimeResponse>",
                t.hour(),
                t.minute(),
                t.second(),
                t.year(),
                t.month(),
                t.day()
            )),
        );
    }
    let signed = uri.path_and_query().map_or(uri.path(), |p| p.as_str());
    if cam.kind.digest && !digest_ok(&headers, signed) {
        if headers.contains_key("authorization") {
            cam.bad_digests.fetch_add(1, Ordering::SeqCst);
        }
        return (
            StatusCode::UNAUTHORIZED,
            [("www-authenticate", r#"Digest realm="fake", nonce="n0nce", qop="auth""#.to_string())],
            String::new(),
        )
            .into_response();
    }
    if cam.kind.refuse || !token_ok(&body) {
        cam.refusals.fetch_add(1, Ordering::SeqCst);
        return xml(StatusCode::BAD_REQUEST, fault("ter:NotAuthorized", "Sender not Authorized"));
    }
    if op == "PullMessages" && cam.kind.hold_pulls && cam.pulls.lock().unwrap().is_empty() {
        // Nothing to say: wait for news up to the pull's timeout (10 s at most).
        let secs = between(&body, "<Timeout>PT", "S</Timeout>")
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(1)
            .min(10);
        let _ = tokio::time::timeout(Duration::from_secs(secs), cam.news.notified()).await;
    }
    xml(StatusCode::OK, cam.answer(&path, &op, &body))
}

impl Cam {
    /// A notification for the next pull (`<wsnt:NotificationMessage>…`).
    pub fn push(&self, message: String) {
        self.pulls.lock().unwrap().push_back(message);
        self.news.notify_waiters();
    }
}

async fn picture(State(cam): State<Arc<Cam>>, uri: axum::http::Uri, headers: HeaderMap) -> Response {
    cam.pictures.fetch_add(1, Ordering::SeqCst);
    if cam.kind.refuse_picture {
        if headers.contains_key("authorization") {
            cam.picture_refusals.fetch_add(1, Ordering::SeqCst);
        }
        return (
            StatusCode::UNAUTHORIZED,
            [("www-authenticate", "Basic realm=\"fake\"")],
            Bytes::new(),
        )
            .into_response();
    }
    if !cam.kind.preset_picture {
        return StatusCode::NOT_FOUND.into_response();
    }
    let query_ok = uri.query().is_some_and(|q| q.contains(&format!("usr={USER}&pwd={PASSWORD}")));
    let basic_want = format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(format!("{USER}:{PASSWORD}"))
    );
    let auth = headers.get("authorization").and_then(|v| v.to_str().ok());
    if query_ok || auth == Some(basic_want.as_str()) {
        return (StatusCode::OK, [("content-type", "image/jpeg")], PRESET_JPEG).into_response();
    }
    if auth.is_some() {
        cam.picture_refusals.fetch_add(1, Ordering::SeqCst);
    }
    (
        StatusCode::UNAUTHORIZED,
        [("www-authenticate", "Basic realm=\"fake\"")],
        Bytes::new(),
    )
        .into_response()
}

/// Starts the fake camera; its address as the hub would be given it.
pub async fn start(kind: Kind) -> (Arc<Cam>, String) {
    start_on(kind, "127.0.0.1:0").await
}

/// Starts the fake camera at `bind`; its address as the hub would be
/// given it (`host:port`).
pub async fn start_on(kind: Kind, bind: &str) -> (Arc<Cam>, String) {
    let cam = Cam::new(kind);
    let listener = tokio::net::TcpListener::bind(bind).await.unwrap();
    let addr = listener.local_addr().unwrap();
    *cam.base.lock().unwrap() = format!("http://{addr}");
    let app = axum::Router::new()
        .route("/onvif/{*path}", axum::routing::post(soap))
        .route("/cgi-bin/snapshot.cgi", axum::routing::get(picture))
        .with_state(Arc::clone(&cam));
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (cam, addr.to_string())
}

/// A line crossed (an `ObjectId`, no on or off: a moment).
pub fn line_crossed() -> String {
    "<wsnt:NotificationMessage><wsnt:Topic Dialect=\"http://www.onvif.org/ver10/tev/topicExpression/ConcreteSet\">tns1:RuleEngine/LineDetector/Crossed</wsnt:Topic>\
     <wsnt:Message><tt:Message UtcTime=\"2026-10-18T12:00:00Z\"><tt:Source><tt:SimpleItem Name=\"Rule\" Value=\"MyLineDetector1\"/></tt:Source>\
     <tt:Data><tt:SimpleItem Name=\"ObjectId\" Value=\"7\"/></tt:Data></tt:Message></wsnt:Message></wsnt:NotificationMessage>"
        .to_string()
}

pub fn tapo_message(item: &str, value: &str) -> String {
    format!(
        "<wsnt:NotificationMessage><wsnt:Topic Dialect=\"http://www.onvif.org/ver10/tev/topicExpression/ConcreteSet\">tns1:RuleEngine/TPSmartEventDetector/TPSmartEvent</wsnt:Topic>\
         <wsnt:Message><tt:Message UtcTime=\"2026-10-18T12:00:00Z\" PropertyOperation=\"Changed\"><tt:Source><tt:SimpleItem Name=\"VideoSourceConfigurationToken\" Value=\"vsconf\"/></tt:Source>\
         <tt:Data><tt:SimpleItem Name=\"{item}\" Value=\"{value}\"/></tt:Data></tt:Message></wsnt:Message></wsnt:NotificationMessage>"
    )
}
