//! Email alerts and FTP uploads end to end (`contracts/hub-api.md` →
//! "Email alerts and FTP uploads"): the camera's own settings through the
//! API with a fake camera, the one FTP destination cloud recording shares
//! in Phone only (ADR 0034), and the hub's own mail through a real SMTP
//! conversation with a small server in the test.

use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use base64::Engine;
use camstead_core::api::*;
use camstead_core::clock::{Clock, SystemClock};
use camstead_core::delivery::*;
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, DriverInfo, SelfUpload, StreamSource};
use camstead_hub::net::Interfaces;
use camstead_hub::push::AwayAlerts;
use camstead_hub::state::AppState;
use camstead_hub::{HubOptions, api};
use futures::StreamExt;
use futures::stream::BoxStream;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::broadcast;
use tower::ServiceExt;

const JPEG: &[u8] = &[0xff, 0xd8, 0xff, 0xe0, 0, 0x10, b'J', b'F', b'I', b'F', 0xff, 0xd9];
/// A camera with no email or FTP of its own.
const PLAIN_HOST: &str = "192.168.1.60";

type Shared<T> = Arc<Mutex<T>>;

/// What the fake camera has and what reached it.
#[derive(Default)]
struct Cam {
    email: Option<CameraEmail>,
    email_writes: Vec<CameraEmailPatch>,
    email_tests: u32,
    ftp: Option<CameraFtp>,
    ftp_writes: Vec<CameraFtpPatch>,
    ftp_tests: u32,
    self_upload: Option<SelfUpload>,
    self_cleared: u32,
}

fn camera_email() -> CameraEmail {
    CameraEmail {
        revision: String::new(),
        enabled: true,
        server: "smtp.example.com".into(),
        port: 587,
        tls: true,
        username: "ca**ra@example.com".into(),
        has_password: true,
        sender_name: "Front Door".into(),
        recipients: vec!["o***r@example.com".into(), String::new(), String::new()],
        attachment: Some(EmailAttachment::Picture),
        attachments: vec![EmailAttachment::None, EmailAttachment::Picture, EmailAttachment::Video],
        interval_seconds: 300,
        intervals: vec![30, 60, 300, 600, 1800],
        schedule: vec![AlarmWeek::always(Trigger::Motion), AlarmWeek::always(Trigger::Person)],
        masked: true,
    }
    .sealed()
}

/// The owner's own FTP server, on.
fn owners_ftp() -> CameraFtp {
    CameraFtp {
        revision: String::new(),
        enabled: true,
        server: "nas.example.com".into(),
        port: 21,
        security: FtpSecurity::Ftps,
        securities: vec![FtpSecurity::Ftp, FtpSecurity::Ftps],
        transfer: FtpTransfer::Passive,
        anonymous: false,
        username: "ca**ra".into(),
        has_password: true,
        folder: "porch".into(),
        stream: StreamId::Sub,
        streams: vec![StreamId::Main, StreamId::Sub],
        content: FtpContent::VideoAndPictures,
        contents: vec![FtpContent::VideoAndPictures, FtpContent::Video, FtpContent::Pictures],
        picture_interval_seconds: 60,
        picture_intervals: vec![5, 60, 300],
        schedule: vec![AlarmWeek::always(Trigger::Motion), AlarmWeek::never(Trigger::Timer)],
        masked: true,
        cloud_recording: false,
    }
    .sealed()
}

struct FakeCamera {
    host: String,
    events: broadcast::Sender<DriverEvent>,
    cam: Shared<Cam>,
}

impl FakeCamera {
    fn own(&self) -> bool {
        self.host != PLAIN_HOST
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
    async fn ptz(&self, _req: &PtzRequest) -> Result<(), DriverError> {
        Ok(())
    }
    async fn siren(&self, _on: bool, _duration: Option<u32>) -> Result<(), DriverError> {
        Ok(())
    }
    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        let rx = self.events.subscribe();
        Ok(futures::stream::unfold(rx, |mut rx| async move { rx.recv().await.ok().map(|e| (e, rx)) }).boxed())
    }
    async fn close(&self) {}

    async fn camera_email(&self) -> Result<CameraEmail, DriverError> {
        let cam = self.cam.lock().unwrap();
        cam.email
            .clone()
            .filter(|_| self.own())
            .ok_or(DriverError::Unsupported("email".into()))
    }
    async fn set_camera_email(&self, patch: &CameraEmailPatch) -> Result<CameraEmail, DriverError> {
        let mut cam = self.cam.lock().unwrap();
        let current = cam.email.clone().ok_or(DriverError::Unsupported("email".into()))?;
        current.check(patch)?;
        let after = current.applied(patch).sealed();
        cam.email = Some(after.clone());
        cam.email_writes.push(patch.clone());
        Ok(after)
    }
    async fn test_camera_email(&self) -> Result<TestOutcome, DriverError> {
        self.cam.lock().unwrap().email_tests += 1;
        Ok(TestOutcome::sent())
    }
    async fn camera_ftp(&self) -> Result<CameraFtp, DriverError> {
        let cam = self.cam.lock().unwrap();
        cam.ftp.clone().filter(|_| self.own()).ok_or(DriverError::Unsupported("ftp".into()))
    }
    async fn set_camera_ftp(&self, patch: &CameraFtpPatch) -> Result<CameraFtp, DriverError> {
        let mut cam = self.cam.lock().unwrap();
        let current = cam.ftp.clone().ok_or(DriverError::Unsupported("ftp".into()))?;
        current.check(patch)?;
        let after = current.applied(patch).sealed();
        cam.ftp = Some(after.clone());
        cam.ftp_writes.push(patch.clone());
        Ok(after)
    }
    async fn test_camera_ftp(&self) -> Result<TestOutcome, DriverError> {
        self.cam.lock().unwrap().ftp_tests += 1;
        Ok(TestOutcome::failed("failed"))
    }
    // Camstead's upload is the same FTP settings, as on a Reolink.
    async fn set_self_upload(&self, upload: &SelfUpload) -> Result<(), DriverError> {
        let mut cam = self.cam.lock().unwrap();
        if let Some(ftp) = cam.ftp.as_mut() {
            ftp.enabled = true;
            ftp.server.clone_from(&upload.host);
            *ftp = ftp.clone().sealed();
        }
        cam.self_upload = Some(upload.clone());
        Ok(())
    }
    async fn clear_self_upload(&self) -> Result<(), DriverError> {
        let mut cam = self.cam.lock().unwrap();
        if let Some(ftp) = cam.ftp.as_mut() {
            ftp.enabled = false;
            ftp.server.clear();
            *ftp = ftp.clone().sealed();
        }
        cam.self_upload = None;
        cam.self_cleared += 1;
        Ok(())
    }
    async fn test_self_upload(&self, _upload: &SelfUpload) -> Result<bool, DriverError> {
        Ok(true)
    }
}

struct FakeFactory {
    events: broadcast::Sender<DriverEvent>,
    cam: Shared<Cam>,
}

#[async_trait]
impl DriverFactory for FakeFactory {
    fn brand(&self) -> &'static str {
        "fake"
    }
    async fn connect(&self, req: &ConnectRequest) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
        let own = req.host != PLAIN_HOST;
        let info = DriverInfo {
            name: if own { "Front Door".into() } else { "Garage".into() },
            model: Some("Fake 1".into()),
            firmware: None,
            serial: None,
            capabilities: Capabilities {
                snapshot: true,
                detections: vec![Detection::Motion, Detection::Person],
                self_upload: own,
                camera_email: own,
                camera_ftp: own,
                ..Capabilities::default()
            },
            streams: vec![StreamInfo {
                id: StreamId::Sub,
                codec: "h264".into(),
                width: 640,
                height: 360,
                fps: 10,
                bitrate_kbps: 512,
            }],
            channel: None,
            extra: json!({}),
            factory_login: false,
        };
        Ok((self.restore(&req.host, "", "", &json!({}))?, info))
    }
    fn restore(&self, host: &str, _u: &str, _p: &str, _x: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        Ok(Arc::new(FakeCamera {
            host: host.into(),
            events: self.events.clone(),
            cam: Arc::clone(&self.cam),
        }))
    }
}

struct Harness {
    state: AppState,
    app: Router,
    events: broadcast::Sender<DriverEvent>,
    cam: Shared<Cam>,
    dir: std::path::PathBuf,
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

async fn harness(alerts: Option<&AwayAlerts>, configure: impl FnOnce(&mut HubOptions)) -> Harness {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let dir = std::env::temp_dir().join(format!("camstead-delivery-test-{}", camstead_core::ids::new_id()));
    let (events, _) = broadcast::channel(16);
    let cam = Arc::new(Mutex::new(Cam {
        email: Some(camera_email()),
        ftp: Some(owners_ftp()),
        ..Cam::default()
    }));
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let mut opts = HubOptions {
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
        clock,
        factories: vec![Arc::new(FakeFactory {
            events: events.clone(),
            cam: Arc::clone(&cam),
        })],
        notifier: alerts.map_or_else(
            || Arc::new(|_: &Camera, _: &Event| {}) as camstead_hub::cameras::Notifier,
            AwayAlerts::notifier,
        ),
        cloud_url: None,
        no_cloud: false,
        this_phone: false,
        hosted_cloud_url: camstead_hub::cloud::CAMSTEAD_CLOUD_URL.into(),
        stun_servers: Vec::new(),
        turn: None,
        relay_status_ttl: camstead_hub::relay::DEFAULT_STATUS_TTL,
        home_networks: Vec::new(),
        can_restart: false,
        random: Arc::new(camstead_core::random::FakeRandom::new(7)),
        secrets_key: None,
    };
    configure(&mut opts);
    let state = camstead_hub::start(opts).await.unwrap();
    // These tests were written for a hub that starts in Home; a new hub
    // starts in Away (ADR 0023, amendment 2026-12-04).
    state.set_mode(ModeKind::Home, None).unwrap();
    if let Some(a) = alerts {
        a.connect(&state).unwrap();
    }
    let app = api::router(state.clone());
    Harness {
        state,
        app,
        events,
        cam,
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
        cam["id"].as_str().unwrap().into()
    }
}

fn code_of(uri: &str) -> String {
    uri.split("&c=").nth(1).unwrap().split('&').next().unwrap().to_string()
}

async fn eventually<F: Fn() -> bool>(what: &str, f: F) {
    for _ in 0..200 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("timed out waiting for {what}");
}

// ---------------------------------------------------------- the camera's email

#[tokio::test]
async fn the_cameras_own_email_reads_masked_and_takes_changes_from_the_owner() {
    let h = harness(None, |_| {}).await;
    let owner = h.owner().await;
    let admin = h.invite(&owner, "admin").await;
    let member = h.invite(&owner, "member").await;
    let cam = h.add_camera(&owner, "192.168.1.50").await;
    let garage = h.add_camera(&owner, PLAIN_HOST).await;
    let path = format!("/v1/cameras/{cam}/email");

    let (status, email, text) = h.call(Method::GET, &path, Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK, "{email}");
    assert_eq!(
        (email["hasPassword"].as_bool(), email["masked"].as_bool()),
        (Some(true), Some(true))
    );
    assert!(email.get("password").is_none() && !text.contains("password\""));
    assert_eq!(email["recipients"], json!(["o***r@example.com", "", ""]));
    assert_eq!(h.call(Method::GET, &path, Some(&admin), None).await.0, StatusCode::OK);
    assert_eq!(h.call(Method::GET, &path, Some(&member), None).await.0, StatusCode::FORBIDDEN);

    // Only the owner writes; the masked slot stays, the password is never
    // shown back.
    let revision = email["revision"].as_str().unwrap().to_string();
    let patch = json!({ "revision": revision, "recipients": [null, "me@example.com", null],
                        "password": "new-smtp-secret", "attachment": "video", "intervalSeconds": 60 });
    assert_eq!(
        h.call(Method::PUT, &path, Some(&admin), Some(patch.clone())).await.0,
        StatusCode::FORBIDDEN
    );
    let (status, after, text) = h.call(Method::PUT, &path, Some(&owner), Some(patch.clone())).await;
    assert_eq!(status, StatusCode::OK, "{after}");
    assert_eq!(after["recipients"], json!(["o***r@example.com", "me@example.com", ""]));
    assert_eq!(
        (after["attachment"].as_str(), after["intervalSeconds"].as_u64()),
        (Some("video"), Some(60))
    );
    assert!(!text.contains("new-smtp-secret"));
    assert_eq!(h.cam.lock().unwrap().email_writes.len(), 1);

    // The old revision is refused; a bad address never reaches the camera.
    let (status, err, _) = h.call(Method::PUT, &path, Some(&owner), Some(patch)).await;
    assert_eq!(
        (status, err["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("setting_changed"))
    );
    let bad = json!({ "revision": after["revision"], "recipients": [null, "not an address", null] });
    assert_eq!(h.call(Method::PUT, &path, Some(&owner), Some(bad)).await.0, StatusCode::BAD_REQUEST);
    let unknown = json!({ "revision": after["revision"], "cc": "x@example.com" });
    assert_eq!(
        h.call(Method::PUT, &path, Some(&owner), Some(unknown)).await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(h.cam.lock().unwrap().email_writes.len(), 1);

    // The camera's own test, the owner's alone.
    assert_eq!(
        h.call(Method::POST, &format!("{path}/test"), Some(&admin), None).await.0,
        StatusCode::FORBIDDEN
    );
    let (status, outcome, _) = h.call(Method::POST, &format!("{path}/test"), Some(&owner), None).await;
    assert_eq!((status, outcome), (StatusCode::OK, json!({ "ok": true })));
    assert_eq!(h.cam.lock().unwrap().email_tests, 1);

    // Audited as the camera's settings.
    let (_, audit, _) = h.call(Method::GET, "/v1/audit", Some(&owner), None).await;
    assert!(
        audit["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["action"] == "cameraSettings" && e["detail"] == "email")
    );

    // A camera without email of its own says so.
    let (status, err, _) = h
        .call(Method::GET, &format!("/v1/cameras/{garage}/email"), Some(&owner), None)
        .await;
    assert_eq!((status, err["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("unsupported")));
    let (_, cams, _) = h.call(Method::GET, "/v1/cameras", Some(&owner), None).await;
    let caps: Vec<(bool, bool)> = cams["cameras"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["capabilities"]["cameraEmail"] == true, c["capabilities"]["cameraFtp"] == true))
        .collect();
    assert!(caps.contains(&(true, true)) && caps.contains(&(false, false)), "{caps:?}");
}

// ------------------------------------------- the camera's FTP and cloud recording

/// A stand-in Camstead cloud for `POST /v1/recording/hub` and FTPS logins.
#[derive(Default)]
struct FakeCloud {
    answer: Option<Value>,
    logins: u32,
}

async fn fake_cloud() -> (String, Shared<FakeCloud>) {
    use axum::extract::State as S;
    use axum::response::IntoResponse;
    let cloud: Shared<FakeCloud> = Arc::default();
    async fn hub(S(c): S<Shared<FakeCloud>>) -> axum::response::Response {
        match &c.lock().unwrap().answer {
            Some(a) => axum::Json(a.clone()).into_response(),
            None => axum::Json(json!({ "cameras": [], "storage": null, "upload": null, "read": null,
                                       "checkAgainAt": "2030-01-01T00:00:00.000Z" }))
            .into_response(),
        }
    }
    async fn ftps(S(c): S<Shared<FakeCloud>>) -> axum::response::Response {
        c.lock().unwrap().logins += 1;
        axum::Json(json!({ "host": "ftps.test", "port": 2121, "user": "c0123456789abcd", "password": "f".repeat(32) })).into_response()
    }
    let app = axum::Router::new()
        .route("/v1/recording/hub", axum::routing::post(hub))
        .route("/v1/recording/ftps", axum::routing::post(ftps))
        .with_state(Arc::clone(&cloud));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (base, cloud)
}

async fn camera_status(h: &Harness, token: &str, what: &str, ok: impl Fn(&Value) -> bool) -> Value {
    for _ in 0..200 {
        let (_, s, _) = h.call(Method::GET, "/v1/cloud-recording", Some(token), None).await;
        if ok(&s["cameras"][0]) {
            return s["cameras"][0].clone();
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("never {what}");
}

/// The camera has one FTP destination (Phone only, ADR 0034): cloud
/// recording never replaces the owner's own upload, and while it uses the
/// camera's FTP the owner can't change it by accident.
#[tokio::test]
async fn the_cameras_one_ftp_is_never_taken_from_under_its_owner() {
    let (url, cloud) = fake_cloud().await;
    let h = harness(None, move |o| {
        o.this_phone = true;
        o.hosted_cloud_url = url;
    })
    .await;
    let owner = h.owner().await;
    let admin = h.invite(&owner, "admin").await;
    let cam = h.add_camera(&owner, "192.168.1.50").await;
    let path = format!("/v1/cameras/{cam}/ftp");
    let (status, ftp, text) = h.call(Method::GET, &path, Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK, "{ftp}");
    assert_eq!((ftp["server"].as_str(), ftp.get("cloudRecording")), (Some("nas.example.com"), None));
    assert!(!text.contains("password\""));

    // A 24/7 plan: the owner's own upload is on, so the hub waits and says
    // why, and the camera keeps its settings.
    let hub_id = h.state.identity.hub_id.clone();
    let prefix = format!("r7/{hub_id}/{cam}/sub/");
    cloud.lock().unwrap().answer = Some(json!({
        "cameras": [{ "cameraId": cam, "state": "active",
                      "streams": [{ "stream": "sub", "record": "continuous", "retentionDays": 7, "schedule": null, "prefix": prefix }],
                      "endedAt": null, "deleteAt": null }],
        "storage": null, "upload": null, "read": null, "checkAgainAt": "2030-01-01T00:00:00.000Z" }));
    h.call(Method::POST, "/v1/cloud-recording/refresh", Some(&owner), None).await;
    let c = camera_status(&h, &owner, "waiting for the owner's FTP", |c| c["upload"]["lastError"].is_string()).await;
    assert_eq!(c["upload"]["lastError"], camstead_hub::cloud_recording::OWN_FTP);
    assert_eq!(c.get("selfUpload"), None);
    {
        let cam = h.cam.lock().unwrap();
        assert!(cam.self_upload.is_none());
        assert_eq!(cam.ftp.as_ref().unwrap().server, "nas.example.com", "untouched");
    }
    assert_eq!(cloud.lock().unwrap().logins, 0, "no login asked for");
    let (_, ftp, _) = h.call(Method::GET, &path, Some(&owner), None).await;
    assert_eq!(ftp.get("cloudRecording"), None, "still the owner's");

    // The owner turns their upload off (the app asks first): cloud
    // recording takes the camera's FTP at once.
    let off = json!({ "revision": ftp["revision"], "enabled": false });
    let (status, after, _) = h.call(Method::PUT, &path, Some(&owner), Some(off)).await;
    assert_eq!((status, after["enabled"].as_bool()), (StatusCode::OK, Some(false)), "{after}");
    camera_status(&h, &owner, "uploading itself", |c| c["selfUpload"] == true).await;
    assert_eq!(h.cam.lock().unwrap().self_upload.as_ref().unwrap().host, "ftps.test");

    // Now it's Camstead's: shown, and closed to edits and tests.
    let (_, ftp, _) = h.call(Method::GET, &path, Some(&owner), None).await;
    assert_eq!(
        (ftp["cloudRecording"].as_bool(), ftp["server"].as_str()),
        (Some(true), Some("ftps.test"))
    );
    let edit = json!({ "revision": ftp["revision"], "server": "nas.example.com" });
    let (status, err, _) = h.call(Method::PUT, &path, Some(&owner), Some(edit)).await;
    assert_eq!((status, err["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("ftp_in_use")));
    let (status, err, _) = h.call(Method::POST, &format!("{path}/test"), Some(&owner), None).await;
    assert_eq!((status, err["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("ftp_in_use")));
    assert_eq!(h.cam.lock().unwrap().ftp_writes.len(), 1, "only the owner's switch-off");

    // The plan ends: cleared, and the FTP is the owner's again.
    cloud.lock().unwrap().answer = Some(json!({
        "cameras": [{ "cameraId": cam, "state": "ended", "streams": [], "endedAt": null, "deleteAt": "2030-01-01T00:00:00.000Z" }],
        "storage": null, "upload": null, "read": null, "checkAgainAt": "2030-01-01T00:00:00.000Z" }));
    h.call(Method::POST, "/v1/cloud-recording/refresh", Some(&owner), None).await;
    eventually("cleared", || h.cam.lock().unwrap().self_cleared == 1).await;
    let (_, ftp, _) = h.call(Method::GET, &path, Some(&owner), None).await;
    assert_eq!(ftp.get("cloudRecording"), None);
    let back = json!({ "revision": ftp["revision"], "enabled": true, "server": "nas.example.com", "folder": "porch/cam" });
    let (status, after, _) = h.call(Method::PUT, &path, Some(&owner), Some(back)).await;
    assert_eq!((status, after["folder"].as_str()), (StatusCode::OK, Some("porch/cam")), "{after}");
    let (status, outcome, _) = h.call(Method::POST, &format!("{path}/test"), Some(&owner), None).await;
    assert_eq!((status, outcome), (StatusCode::OK, json!({ "ok": false, "reason": "failed" })));
}

// ----------------------------------------------------------- the hub's own mail

/// What the test's mail server received.
#[derive(Default, Debug)]
struct Mailbox {
    logins: Vec<(String, String)>,
    mails: Vec<String>,
}

/// A small SMTP server: plain, `AUTH PLAIN`, every message kept. `refuse`
/// answers logins with 535.
async fn smtp_sink(refuse: bool) -> (u16, Shared<Mailbox>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let mailbox: Shared<Mailbox> = Arc::default();
    let mb = Arc::clone(&mailbox);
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
                        "AUTH" => {
                            let blob = line.split(' ').nth(2).unwrap_or("");
                            let raw = base64::engine::general_purpose::STANDARD.decode(blob).unwrap_or_default();
                            let parts: Vec<String> = raw.split(|b| *b == 0).map(|p| String::from_utf8_lossy(p).into()).collect();
                            if parts.len() == 3 {
                                mb.lock().unwrap().logins.push((parts[1].clone(), parts[2].clone()));
                            }
                            if refuse { b"535 5.7.8 bad login\r\n" } else { b"235 ok\r\n" }
                        }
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
                            mb.lock().unwrap().mails.push(data);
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
    (port, mailbox)
}

fn hub_email(port: u16, cam: &str) -> Value {
    json!({ "enabled": true, "server": "127.0.0.1", "port": port, "security": "none",
            "username": "hub@example.com", "password": "smtp-secret-123", "from": "hub@example.com",
            "recipients": ["me@example.com", "you@example.com"], "intervalSeconds": 300, "picture": true,
            "cameras": [{ "cameraId": cam, "kinds": ["person", "visitor"] }] })
}

#[tokio::test]
async fn the_hub_mails_the_alerts_it_pushes_with_their_picture() {
    let alerts = AwayAlerts::default();
    let h = harness(Some(&alerts), |_| {}).await;
    let owner = h.owner().await;
    let admin = h.invite(&owner, "admin").await;
    let cam = h.add_camera(&owner, PLAIN_HOST).await;
    eventually("event subscription", || h.events.receiver_count() > 0).await;
    let (port, mailbox) = smtp_sink(false).await;

    // A fresh hub mails nothing; the settings are the owner's alone.
    let (status, s, _) = h.call(Method::GET, "/v1/hub/email", Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (s["available"].as_bool(), s["enabled"].as_bool(), s["hasPassword"].as_bool()),
        (Some(true), Some(false), Some(false))
    );
    assert_eq!(
        h.call(Method::GET, "/v1/hub/email", Some(&admin), None).await.0,
        StatusCode::FORBIDDEN
    );

    // Checked before saving.
    let mut bad = hub_email(port, &cam);
    bad["recipients"] = json!([]);
    assert_eq!(
        h.call(Method::PUT, "/v1/hub/email", Some(&owner), Some(bad)).await.0,
        StatusCode::BAD_REQUEST
    );
    let mut bad = hub_email(port, "no-such-camera");
    bad["enabled"] = json!(true);
    assert_eq!(
        h.call(Method::PUT, "/v1/hub/email", Some(&owner), Some(bad)).await.0,
        StatusCode::BAD_REQUEST
    );
    let mut bad = hub_email(port, &cam);
    bad["server"] = json!("smtp.example.com"); // a login in the clear over the internet
    assert_eq!(
        h.call(Method::PUT, "/v1/hub/email", Some(&owner), Some(bad)).await.0,
        StatusCode::BAD_REQUEST
    );

    // Saved: the password is never shown back, and kept when left out.
    let (status, saved, text) = h
        .call(Method::PUT, "/v1/hub/email", Some(&owner), Some(hub_email(port, &cam)))
        .await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(saved["hasPassword"], true);
    assert!(!text.contains("smtp-secret-123"));
    let mut again = hub_email(port, &cam);
    again.as_object_mut().unwrap().remove("password");
    let (_, saved, _) = h.call(Method::PUT, "/v1/hub/email", Some(&owner), Some(again)).await;
    assert_eq!(saved["hasPassword"], true, "kept");
    let (_, audit, _) = h.call(Method::GET, "/v1/audit", Some(&owner), None).await;
    assert_eq!(audit["entries"][0]["action"], "emailSaved");
    assert_eq!(audit["entries"][0]["detail"], "on");

    // The test mail, with the saved login.
    let (status, outcome, _) = h.call(Method::POST, "/v1/hub/email/test", Some(&owner), None).await;
    assert_eq!((status, outcome), (StatusCode::OK, json!({ "ok": true })));
    {
        let mb = mailbox.lock().unwrap();
        assert_eq!(mb.logins, vec![("hub@example.com".to_string(), "smtp-secret-123".to_string())]);
        assert!(mb.mails[0].contains("Subject: Camstead test mail"), "{}", mb.mails[0]);
        assert!(mb.mails[0].contains("me@example.com") && mb.mails[0].contains("you@example.com"));
    }

    // At home: no mail (like pushes).
    h.events.send(DriverEvent::Detections(BTreeSet::from([Detection::Person]))).unwrap();
    eventually("event", || h.state.store.events(None, None, None, 10).unwrap().len() == 1).await;
    h.events.send(DriverEvent::Detections(BTreeSet::new())).unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(mailbox.lock().unwrap().mails.len(), 1, "just the test");

    // Away: a person mails, with the event's picture.
    h.call(Method::PUT, "/v1/mode", Some(&owner), Some(json!({ "mode": "away" }))).await;
    h.events.send(DriverEvent::Detections(BTreeSet::from([Detection::Person]))).unwrap();
    eventually("alert mail", || mailbox.lock().unwrap().mails.len() == 2).await;
    {
        let mb = mailbox.lock().unwrap();
        let mail = &mb.mails[1];
        assert!(mail.contains("Subject: Garage saw someone"), "{mail}");
        assert!(mail.contains("image/jpeg") && mail.contains("garage-"), "{mail}");
        let jpeg = base64::engine::general_purpose::STANDARD.encode(JPEG);
        assert!(mail.contains(&jpeg), "the event's picture");
    }
    // Motion isn't chosen, and a second person within the interval waits.
    h.events.send(DriverEvent::Detections(BTreeSet::new())).unwrap();
    h.events.send(DriverEvent::Detections(BTreeSet::from([Detection::Motion]))).unwrap();
    h.events.send(DriverEvent::Detections(BTreeSet::new())).unwrap();
    h.events.send(DriverEvent::Detections(BTreeSet::from([Detection::Person]))).unwrap();
    eventually("four events", || h.state.store.events(None, None, None, 10).unwrap().len() == 4).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(mailbox.lock().unwrap().mails.len(), 2);
    let (_, s, _) = h.call(Method::GET, "/v1/hub/email", Some(&owner), None).await;
    assert!(s["lastSentAt"].is_string() && s["lastError"].is_null(), "{s}");

    // A removed camera mails no more.
    h.call(Method::DELETE, &format!("/v1/cameras/{cam}"), Some(&owner), None).await;
    let (_, s, _) = h.call(Method::GET, "/v1/hub/email", Some(&owner), None).await;
    assert_eq!(s["cameras"], json!([]));
}

#[tokio::test]
async fn a_refused_login_is_said_and_the_hub_inside_the_app_mails_nothing() {
    let h = harness(None, |_| {}).await;
    let owner = h.owner().await;
    let cam = h.add_camera(&owner, PLAIN_HOST).await;
    let (port, _) = smtp_sink(true).await;
    // Nothing to test yet.
    assert_eq!(
        h.call(Method::POST, "/v1/hub/email/test", Some(&owner), None).await.0,
        StatusCode::BAD_REQUEST
    );
    h.call(Method::PUT, "/v1/hub/email", Some(&owner), Some(hub_email(port, &cam)))
        .await;
    let (status, outcome, _) = h.call(Method::POST, "/v1/hub/email/test", Some(&owner), None).await;
    assert_eq!((status, outcome), (StatusCode::OK, json!({ "ok": false, "reason": "login" })));
    // And nothing listens: unreachable.
    let mut gone = hub_email(1, &cam);
    gone.as_object_mut().unwrap().remove("password");
    h.call(Method::PUT, "/v1/hub/email", Some(&owner), Some(gone)).await;
    tokio::time::sleep(Duration::from_secs(10)).await; // the test's own rate
    let (_, outcome, _) = h.call(Method::POST, "/v1/hub/email/test", Some(&owner), None).await;
    assert_eq!(outcome, json!({ "ok": false, "reason": "unreachable" }));

    // Phone only: the hub inside the app runs only while the app does.
    let phone = harness(None, |o| o.this_phone = true).await;
    let owner = phone.owner().await;
    let (_, s, _) = phone.call(Method::GET, "/v1/hub/email", Some(&owner), None).await;
    assert_eq!(s["available"], false);
    let (status, err, _) = phone
        .call(Method::PUT, "/v1/hub/email", Some(&owner), Some(hub_email(port, "x")))
        .await;
    assert_eq!((status, err["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("unsupported")));
    assert_eq!(
        phone.call(Method::POST, "/v1/hub/email/test", Some(&owner), None).await.0,
        StatusCode::CONFLICT
    );
}

/// A stand-in UnifiedPush distributor: counts what it's sent.
async fn distributor() -> (String, Shared<usize>) {
    let seen: Shared<usize> = Arc::default();
    let s = Arc::clone(&seen);
    let app = Router::new().route(
        "/up",
        axum::routing::post(move || {
            let s = Arc::clone(&s);
            async move {
                *s.lock().unwrap() += 1;
                StatusCode::CREATED
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}/up?up=1"), seen)
}

/// A doorbell's motion every few seconds in Away (ADR 0019, 2026-12-10):
/// the first pushes, the rest of the spell is only kept; a ring still
/// pushes.
#[tokio::test]
async fn a_busy_camera_pushes_once_a_spell_and_a_ring_still_does() {
    use aws_lc_rs::agreement::{ECDH_P256, PrivateKey, X25519};
    use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
    let alerts = AwayAlerts::default();
    let h = harness(Some(&alerts), |_| {}).await;
    let owner = h.owner().await;
    h.add_camera(&owner, PLAIN_HOST).await;
    let (endpoint, pushed) = distributor().await;
    let device_key = PrivateKey::generate(&X25519).unwrap();
    let web_key = PrivateKey::generate(&ECDH_P256).unwrap();
    let reg = json!({
        "provider": "unifiedpush",
        "token": endpoint,
        "publicKey": B64.encode(device_key.compute_public_key().unwrap().as_ref()),
        "webPush": {
            "p256dh": B64.encode(web_key.compute_public_key().unwrap().as_ref()),
            "auth": B64.encode([7u8; 16]),
        },
    });
    let (status, _, _) = h.call(Method::PUT, "/v1/devices/current/push", Some(&owner), Some(reg)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    h.call(Method::PUT, "/v1/mode", Some(&owner), Some(json!({ "mode": "away" }))).await;
    // Every kind on, plain motion too (an older app's lists).
    h.call(Method::PUT, "/v1/devices/current/notifications", Some(&owner), Some(json!({})))
        .await;
    eventually("event subscription", || h.events.receiver_count() > 0).await;
    let events = || h.state.store.events(None, None, None, 50).unwrap().len();

    for n in 1..=3 {
        h.events.send(DriverEvent::Detections(BTreeSet::from([Detection::Motion]))).unwrap();
        eventually("motion", || events() == n).await;
        h.events.send(DriverEvent::Detections(BTreeSet::new())).unwrap();
    }
    eventually("the first push", || *pushed.lock().unwrap() == 1).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(*pushed.lock().unwrap(), 1, "one alert for the spell");

    h.events
        .send(DriverEvent::Detections(BTreeSet::from([Detection::Visitor])))
        .unwrap();
    eventually("the ring's push", || *pushed.lock().unwrap() == 2).await;
    assert_eq!(events(), 4, "every event kept");
}
