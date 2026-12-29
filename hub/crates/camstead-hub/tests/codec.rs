//! The camera's video codec end to end (2026-10-18, ADR 0051;
//! `contracts/hub-api.md` → "Video codec"): the API with a fake camera
//! whose encoders send H.265 until the owner switches them.

use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use camstead_core::api::*;
use camstead_core::clock::{Clock, SystemClock};
use camstead_core::codec::{CameraCodec, VideoEncoder};
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, DriverInfo, StreamSource};
use camstead_hub::net::Interfaces;
use camstead_hub::state::AppState;
use camstead_hub::{HubOptions, api};
use futures::StreamExt;
use futures::stream::BoxStream;
use serde_json::{Value, json};
use tokio::sync::broadcast;
use tower::ServiceExt;

/// A camera that sends H.264 already: no switch.
const PLAIN_HOST: &str = "192.168.1.61";

#[derive(Default)]
struct Cam {
    h265: bool,
    switches: u32,
    /// Read again after a switch, as the ONVIF driver does.
    reread: bool,
    refreshes: u32,
}

type Shared = Arc<Mutex<Cam>>;

fn info(host: &str, h265: bool) -> DriverInfo {
    let codec = if h265 { "h265" } else { "h264" };
    DriverInfo {
        name: "Drive".into(),
        model: Some("Hikvision DS-2CD2143G2-I".into()),
        firmware: None,
        serial: None,
        capabilities: Capabilities {
            snapshot: true,
            detections: vec![Detection::Motion],
            codec_switch: h265 && host != PLAIN_HOST,
            ..Capabilities::default()
        },
        streams: vec![StreamInfo {
            id: StreamId::Main,
            codec: codec.into(),
            width: 2560,
            height: 1440,
            fps: 20,
            bitrate_kbps: 4096,
        }],
        channel: None,
        extra: json!({}),
        factory_login: false,
    }
}

fn codec(h265: bool) -> CameraCodec {
    let codec = if h265 { "h265" } else { "h264" };
    CameraCodec {
        encoders: vec![VideoEncoder {
            codec: codec.into(),
            width: 2560,
            height: 1440,
            fps: 20,
            codecs: vec!["h264".into(), "h265".into()],
            stream: Some(StreamId::Main),
        }],
        can_switch: h265,
    }
}

struct FakeCamera {
    host: String,
    events: broadcast::Sender<DriverEvent>,
    cam: Shared,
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
        Err(DriverError::Unsupported("snapshot".into()))
    }
    async fn ptz(&self, _req: &PtzRequest) -> Result<(), DriverError> {
        Ok(())
    }
    async fn siren(&self, _on: bool, _duration: Option<u32>) -> Result<(), DriverError> {
        panic!("a sound was played");
    }
    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        let rx = self.events.subscribe();
        Ok(futures::stream::unfold(rx, |mut rx| async move { rx.recv().await.ok().map(|e| (e, rx)) }).boxed())
    }
    async fn close(&self) {}

    async fn refresh_info(&self) -> Result<Option<DriverInfo>, DriverError> {
        let mut cam = self.cam.lock().unwrap();
        cam.refreshes += 1;
        if !std::mem::take(&mut cam.reread) {
            return Ok(None);
        }
        Ok(Some(info(&self.host, cam.h265)))
    }
    async fn video_codec(&self) -> Result<CameraCodec, DriverError> {
        Ok(codec(self.cam.lock().unwrap().h265))
    }
    async fn set_video_codec(&self, to: &str) -> Result<CameraCodec, DriverError> {
        assert_eq!(to, "h264");
        let mut cam = self.cam.lock().unwrap();
        cam.h265 = false;
        cam.switches += 1;
        cam.reread = true;
        Ok(codec(false))
    }
}

struct FakeFactory {
    events: broadcast::Sender<DriverEvent>,
    cam: Shared,
}

#[async_trait]
impl DriverFactory for FakeFactory {
    fn brand(&self) -> &'static str {
        "fake"
    }
    async fn connect(&self, req: &ConnectRequest) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
        let h265 = self.cam.lock().unwrap().h265;
        Ok((self.restore(&req.host, "", "", &json!({}))?, info(&req.host, h265)))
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
    cam: Shared,
    dir: std::path::PathBuf,
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

async fn harness() -> Harness {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let dir = std::env::temp_dir().join(format!("camstead-codec-test-{}", camstead_core::ids::new_id()));
    let (events, _) = broadcast::channel(16);
    let cam = Arc::new(Mutex::new(Cam {
        h265: true,
        ..Cam::default()
    }));
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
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
        clock,
        factories: vec![Arc::new(FakeFactory {
            events,
            cam: Arc::clone(&cam),
        })],
        notifier: Arc::new(|_: &Camera, _: &Event| {}) as camstead_hub::cameras::Notifier,
        cloud_url: None,
        no_cloud: false,
        this_phone: false,
        hosted_cloud_url: camstead_hub::cloud::CAMSTEAD_CLOUD_URL.into(),
        stun_servers: Vec::new(),
        turn: None,
        relay_status_ttl: camstead_hub::relay::DEFAULT_STATUS_TTL,
        home_networks: Vec::new(),
        can_restart: false,
        random: Arc::new(camstead_core::random::FakeRandom::new(11)),
        secrets_key: None,
    };
    let state = camstead_hub::start(opts).await.unwrap();
    let app = api::router(state.clone());
    Harness { state, app, cam, dir }
}

impl Harness {
    async fn call(&self, method: Method, path: &str, token: Option<&str>, body: Option<Value>) -> (StatusCode, Value) {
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
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    async fn pair_code(&self, code: &str, name: &str) -> String {
        let (status, body) = self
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
        let (status, link) = self
            .call(Method::POST, "/v1/invites", Some(by), Some(json!({ "role": role })))
            .await;
        assert_eq!(status, StatusCode::OK, "{link}");
        self.pair_code(&code_of(link["uri"].as_str().unwrap()), role).await
    }

    async fn add_camera(&self, token: &str, host: &str) -> String {
        let (status, cam) = self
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

#[tokio::test]
async fn the_owner_switches_an_h265_camera_to_h264() {
    let h = harness().await;
    let owner = h.owner().await;
    let admin = h.invite(&owner, "admin").await;
    let member = h.invite(&owner, "member").await;
    let cam = h.add_camera(&owner, "192.168.1.60").await;
    let (_, camera) = h.call(Method::GET, &format!("/v1/cameras/{cam}"), Some(&owner), None).await;
    assert_eq!(camera["capabilities"]["codecSwitch"], true);
    assert_eq!(camera["streams"][0]["codec"], "h265");
    let path = format!("/v1/cameras/{cam}/codec");
    // Managers read it; members don't.
    let (status, read) = h.call(Method::GET, &path, Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK, "{read}");
    assert_eq!(read, serde_json::to_value(codec(true)).unwrap());
    assert_eq!(h.call(Method::GET, &path, Some(&member), None).await.0, StatusCode::FORBIDDEN);
    // Only the owner switches, and only to H.264.
    let h264 = json!({ "codec": "h264" });
    assert_eq!(
        h.call(Method::PUT, &path, Some(&admin), Some(h264.clone())).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        h.call(Method::PUT, &path, Some(&owner), Some(json!({ "codec": "h265" }))).await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        h.call(Method::PUT, &path, Some(&owner), Some(json!({ "codec": "h264", "x": 1 })))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(h.cam.lock().unwrap().switches, 0);
    // The event loop's own read first (it reads the camera when it
    // subscribes), so the next one is the switch's.
    for _ in 0..200 {
        if h.cam.lock().unwrap().refreshes > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(h.cam.lock().unwrap().refreshes, 1);
    let mut ws = h.state.ws.subscribe();
    let started = std::time::Instant::now();
    let (status, after) = h.call(Method::PUT, &path, Some(&owner), Some(h264)).await;
    assert_eq!(status, StatusCode::OK, "{after}");
    assert_eq!(after["canSwitch"], false);
    assert_eq!(after["encoders"][0]["codec"], "h264");
    assert_eq!(h.cam.lock().unwrap().switches, 1);
    // A moment later the camera is read again and sent to the apps.
    let camera = tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            if let Ok(WsMessage::Camera { camera }) = ws.recv().await
                && camera.id == cam
                && camera.streams.iter().any(|s| s.codec == "h264")
            {
                return camera;
            }
        }
    })
    .await
    .expect("the camera's new codec on the WebSocket");
    assert!(!camera.capabilities.codec_switch);
    assert!(started.elapsed() >= Duration::from_secs(4), "after the encoders settled");
    assert_eq!(h.cam.lock().unwrap().refreshes, 2);
    // Nothing left to switch: the route says so.
    let (status, err) = h.call(Method::GET, &path, Some(&owner), None).await;
    assert_eq!(status, StatusCode::CONFLICT, "{err}");
    assert_eq!(err["error"]["code"], "unsupported");
    // In the activity log.
    let (_, page) = h.call(Method::GET, "/v1/audit", Some(&owner), None).await;
    assert!(
        page["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["action"] == "cameraSettings" && e["detail"] == "codec"),
        "{page}"
    );
}

#[tokio::test]
async fn a_camera_without_a_switch_answers_unsupported() {
    let h = harness().await;
    let owner = h.owner().await;
    let cam = h.add_camera(&owner, PLAIN_HOST).await;
    let path = format!("/v1/cameras/{cam}/codec");
    let (status, err) = h.call(Method::GET, &path, Some(&owner), None).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(err["error"]["code"], "unsupported");
    let (status, _) = h.call(Method::PUT, &path, Some(&owner), Some(json!({ "codec": "h264" }))).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(h.cam.lock().unwrap().switches, 0);
}
