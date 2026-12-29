//! Pictures from a keyframe for cameras with none of their own (ADR 0106),
//! through the API: fake RTSP cameras sending ffmpeg's testsrc2 in H.264
//! (never a real camera's picture). A plain RTSP camera reports
//! `snapshot` and its picture is a JPEG of the stream's size, after a
//! restart too; an H.265 one, a battery camera and one whose video needs
//! its maker's cloud get none; privacy mode refuses; an event gets its
//! picture; a camera with its own picture keeps it; a camera that serves
//! one stream at a time is never given a second one.

use std::collections::{BTreeSet, HashMap};
use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use camstead_core::api::*;
use camstead_core::clock::SystemClock;
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, DriverInfo, StreamSource};
use camstead_hub::cameras::Notifier;
use camstead_hub::net::Interfaces;
use camstead_hub::state::AppState;
use camstead_hub::{HubOptions, api};
use camstead_media::SourceKey;
use camstead_rtsps::fake::{Codec, FakeCamera, Options};
use futures::StreamExt;
use futures::stream::BoxStream;
use serde_json::{Value, json};
use tokio::sync::broadcast;
use tower::ServiceExt;

/// ffmpeg's testsrc2, 480×270, Constrained Baseline, a keyframe every 15
/// frames (the fake Ring cloud's).
const PATTERN_480: &[u8] = camstead_ring::fake::TEST_PATTERN;
/// testsrc2 at 160×90, High profile: a keyframe, then a P frame.
const PATTERN_160: &[u8] = include_bytes!("../../camstead-picture/tests/fixtures/testsrc2-160x90-high.h264");
/// A camera's own picture (not decoded by anything here).
const OWN_JPEG: &[u8] = b"\xff\xd8\xff\xe0 the camera's own picture \xff\xd9";

const USER: &str = "admin";
const PASS: &str = "Fake-rtsps-1";

/// A plain RTSP camera at `/live` sending `pattern` (H.264), or H.265
/// placeholders when `pattern` is `None`.
async fn camera(pattern: Option<&[u8]>) -> FakeCamera {
    FakeCamera::start(Options {
        plain: true,
        audio: false,
        streams: vec![("/live".into(), if pattern.is_some() { Codec::H264 } else { Codec::H265 })],
        h264: pattern.map(|p| Arc::from(camstead_rtsps::fake::access_units(p))),
        ..Options::default()
    })
    .await
}

// ---- a driver whose capabilities a test picks, streaming from the fake

/// What a test asks of a `picture-fake` camera, by its host
/// ([`Hub::add_fake`]); its links come with `POST /v1/cameras`.
#[derive(Clone, Default)]
struct Asked {
    sub: String,
    main: Option<String>,
    own_snapshot: bool,
    battery: bool,
    cloud_video: bool,
    single_stream: bool,
}

struct Fake {
    host: String,
    asked: Asked,
    events: broadcast::Sender<DriverEvent>,
    private: Mutex<bool>,
    snapshots: Arc<Mutex<u32>>,
}

#[async_trait]
impl CameraDriver for Fake {
    fn host(&self) -> &str {
        &self.host
    }
    fn stream_source(&self, stream: StreamId) -> StreamSource {
        let url = match (stream, &self.asked.main) {
            (StreamId::Main, Some(main)) => main.clone(),
            _ => self.asked.sub.clone(),
        };
        StreamSource {
            url,
            username: USER.into(),
            password: PASS.into(),
        }
    }
    async fn snapshot(&self, _stream: StreamId) -> Result<bytes::Bytes, DriverError> {
        *self.snapshots.lock().unwrap() += 1;
        if self.asked.own_snapshot {
            Ok(bytes::Bytes::from_static(OWN_JPEG))
        } else {
            Err(DriverError::Unsupported("no pictures of its own".into()))
        }
    }
    async fn ptz(&self, _req: &PtzRequest) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("ptz".into()))
    }
    async fn siren(&self, _on: bool, _d: Option<u32>) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("siren".into()))
    }
    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        let rx = self.events.subscribe();
        Ok(futures::stream::unfold(rx, |mut rx| async move { rx.recv().await.ok().map(|e| (e, rx)) }).boxed())
    }
    async fn close(&self) {}
    async fn set_privacy(&self, on: bool) -> Result<bool, DriverError> {
        *self.private.lock().unwrap() = on;
        Ok(on)
    }
    fn single_stream(&self, _model: Option<&str>) -> bool {
        self.asked.single_stream
    }
}

struct Factory {
    events: broadcast::Sender<DriverEvent>,
    snapshots: Arc<Mutex<u32>>,
    asked: Mutex<HashMap<String, Asked>>,
}

impl Factory {
    fn driver(&self, host: &str, asked: Asked) -> Arc<Fake> {
        Arc::new(Fake {
            host: host.into(),
            asked,
            events: self.events.clone(),
            private: Mutex::new(false),
            snapshots: Arc::clone(&self.snapshots),
        })
    }
}

#[async_trait]
impl DriverFactory for Factory {
    fn brand(&self) -> &'static str {
        "picture-fake"
    }
    async fn connect(&self, req: &ConnectRequest) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
        // What the test registered for this host, with the links it sent.
        let mut asked = self.asked.lock().unwrap().get(&req.host).cloned().unwrap_or_default();
        asked.sub = req.options["subUrl"].as_str().unwrap_or_default().into();
        asked.main = req.options["mainUrl"].as_str().map(str::to_string);
        let stream = |id, w, h| StreamInfo {
            id,
            codec: "h264".into(),
            width: w,
            height: h,
            fps: 10,
            bitrate_kbps: 0,
        };
        let mut streams = vec![stream(StreamId::Sub, 480, 270)];
        if asked.main.is_some() {
            streams.push(stream(StreamId::Main, 480, 270));
        }
        let info = DriverInfo {
            name: format!("Camera {}", req.host),
            model: Some("Fake".into()),
            firmware: None,
            serial: None,
            capabilities: Capabilities {
                snapshot: asked.own_snapshot,
                privacy: true,
                battery: asked.battery,
                detections: vec![Detection::Person],
                // Keys from a maker's cloud, video at home (as Xiaomi's).
                cloud_video: asked.cloud_video.then(|| "maker".to_string()),
                local_video: asked.cloud_video,
                ..Capabilities::default()
            },
            streams,
            channel: None,
            extra: json!({}),
            factory_login: false,
        };
        self.asked.lock().unwrap().insert(req.host.clone(), asked.clone());
        Ok((self.driver(&req.host, asked), info))
    }
    fn restore(&self, host: &str, _u: &str, _p: &str, _x: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        let asked = self.asked.lock().unwrap().get(host).cloned().unwrap_or_default();
        Ok(self.driver(host, asked))
    }
}

// ---- the hub

struct Hub {
    state: AppState,
    app: Router,
    owner: String,
    events: broadcast::Sender<DriverEvent>,
    /// The fake driver's own snapshot calls.
    driver_snapshots: Arc<Mutex<u32>>,
    fake: Arc<Factory>,
}

async fn hub(dir: &std::path::Path) -> Hub {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let notifier: Notifier = Arc::new(|_: &Camera, _: &Event| {});
    let (events, _) = broadcast::channel(16);
    let snapshots = Arc::new(Mutex::new(0));
    let fake = Arc::new(Factory {
        events: events.clone(),
        snapshots: Arc::clone(&snapshots),
        asked: Mutex::new(HashMap::new()),
    });
    let factories: Vec<Arc<dyn DriverFactory>> = vec![Arc::new(camstead_rtsp::RtspFactory), Arc::clone(&fake) as Arc<dyn DriverFactory>];
    let opts = HubOptions {
        data_dir: dir.to_path_buf(),
        interfaces: Interfaces {
            lan: vec![IpAddr::V4(Ipv4Addr::LOCALHOST)],
            ..Default::default()
        },
        watch_network: false,
        watch_disk: false,
        advertise: Vec::new(),
        api_port: 8443,
        udp_port: 0,
        clock: Arc::new(SystemClock),
        factories,
        notifier,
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
    let state = camstead_hub::start(opts).await.unwrap();
    let app = api::router(state.clone());
    let mut h = Hub {
        state,
        app,
        owner: String::new(),
        events,
        driver_snapshots: snapshots,
        fake,
    };
    h.owner = h.pair("Owner").await;
    h
}

impl Hub {
    async fn request(&self, method: Method, path: &str, body: Option<Value>) -> (StatusCode, Vec<u8>) {
        let mut req = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {}", self.owner));
        let req = match body {
            Some(b) => {
                req = req.header("content-type", "application/json");
                req.body(Body::from(b.to_string())).unwrap()
            }
            None => req.body(Body::empty()).unwrap(),
        };
        let resp = self.app.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let bytes = axum::body::to_bytes(resp.into_body(), 1 << 22).await.unwrap();
        (status, bytes.to_vec())
    }

    async fn call(&self, method: Method, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        let (status, bytes) = self.request(method, path, body).await;
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    async fn pair(&self, name: &str) -> String {
        let uri = api::next_pairing_code(&self.state).unwrap().uri;
        let code = uri.split("&c=").nth(1).unwrap().split('&').next().unwrap().to_string();
        let req = Request::builder()
            .method(Method::POST)
            .uri("/v1/pair")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({ "code": code, "deviceName": name, "platform": "android" }).to_string(),
            ))
            .unwrap();
        let resp = self.app.clone().oneshot(req).await.unwrap();
        let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap();
        let v: Value = serde_json::from_slice(&bytes).unwrap();
        v["token"].as_str().unwrap().to_string()
    }

    async fn add(&self, body: Value) -> String {
        let (status, added) = self.call(Method::POST, "/v1/cameras", Some(body)).await;
        assert_eq!(status, StatusCode::CREATED, "{added}");
        added["id"].as_str().unwrap().to_string()
    }

    /// A `picture-fake` camera on `sub` (and `main`), as `asked` says.
    async fn add_fake(&self, host: &str, sub: &FakeCamera, main: Option<&FakeCamera>, asked: Asked) -> String {
        self.fake.asked.lock().unwrap().insert(host.to_string(), asked);
        let mut body = json!({
            "brand": "picture-fake", "host": host, "username": USER, "password": PASS,
            "subUrl": sub.url("/live"),
        });
        if let Some(m) = main {
            body["mainUrl"] = json!(m.url("/live"));
        }
        self.add(body).await
    }

    async fn camera(&self, id: &str) -> Value {
        self.call(Method::GET, &format!("/v1/cameras/{id}"), None).await.1
    }

    async fn camera_until(&self, id: &str, what: &str, ok: impl Fn(&Value) -> bool) -> Value {
        for _ in 0..150 {
            let c = self.camera(id).await;
            if ok(&c) {
                return c;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("{what}: {}", self.camera(id).await);
    }

    async fn snapshot(&self, id: &str, stream: &str) -> (StatusCode, Vec<u8>) {
        self.request(Method::GET, &format!("/v1/cameras/{id}/snapshot?stream={stream}"), None)
            .await
    }

    fn source(&self, id: &str, stream: StreamId) -> camstead_media::Source {
        self.state.engine.source(&SourceKey::new(id, stream)).expect("a registered stream")
    }
}

/// A JPEG's size from its frame header (SOF0–SOF2).
fn jpeg_size(jpeg: &[u8]) -> Option<(u16, u16)> {
    if !jpeg.starts_with(&[0xff, 0xd8]) {
        return None;
    }
    let mut i = 2;
    while i + 9 < jpeg.len() {
        if jpeg[i] != 0xff {
            return None;
        }
        let marker = jpeg[i + 1];
        let len = usize::from(u16::from_be_bytes([jpeg[i + 2], jpeg[i + 3]]));
        if (0xc0..=0xc2).contains(&marker) {
            let h = u16::from_be_bytes([jpeg[i + 5], jpeg[i + 6]]);
            let w = u16::from_be_bytes([jpeg[i + 7], jpeg[i + 8]]);
            return Some((w, h));
        }
        i += 2 + len;
    }
    None
}

fn temp_dir() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("camstead-pictures-test-{}", camstead_core::ids::new_id()))
}

fn code(body: &[u8]) -> Option<String> {
    serde_json::from_slice::<Value>(body).ok()?["error"]["code"]
        .as_str()
        .map(str::to_string)
}

#[tokio::test]
async fn a_plain_rtsp_camera_gets_pictures_from_its_keyframes() {
    let main = camera(Some(PATTERN_480)).await;
    let sub = camera(Some(PATTERN_160)).await;
    let dir = temp_dir();
    let h = hub(&dir).await;
    let id = h
        .add(json!({
            "brand": "rtsp", "host": "", "username": USER, "password": PASS, "name": "Porch",
            "mainUrl": main.url("/live"), "subUrl": sub.url("/live"),
        }))
        .await;
    // The driver has no picture; the hub says it has one.
    let stored = h.state.store.camera(&id).unwrap().unwrap();
    assert!(
        stored.info_json.contains("\"snapshot\":false"),
        "the driver's own: {}",
        stored.info_json
    );
    let cam = h.camera(&id).await;
    assert_eq!(cam["capabilities"]["snapshot"], true, "{cam}");
    h.camera_until(&id, "online", |c| c["status"] == "online").await;

    // The small picture from the sub stream, at its size.
    let (status, jpeg) = h.snapshot(&id, "sub").await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&jpeg));
    assert_eq!(jpeg_size(&jpeg), Some((160, 90)));
    // The full one from main, opened for it and let go.
    let main_source = h.source(&id, StreamId::Main);
    assert!(!main_source.is_running(), "main waits for a viewer");
    let (status, jpeg) = h.snapshot(&id, "main").await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&jpeg));
    assert_eq!(jpeg_size(&jpeg), Some((480, 270)));
    assert_eq!(main_source.users(), 0, "the picture let main go");
    // Within the cache's 2 s, the same bytes.
    assert_eq!(h.snapshot(&id, "main").await.1, jpeg);

    // A new hub on the same data: the camera says so before its video is up.
    drop(h);
    let h = hub(&dir).await;
    assert_eq!(h.camera(&id).await["capabilities"]["snapshot"], true);
    h.camera_until(&id, "online again", |c| c["status"] == "online").await;
    let (status, jpeg) = h.snapshot(&id, "sub").await;
    assert_eq!((status, jpeg_size(&jpeg)), (StatusCode::OK, Some((160, 90))));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A picture request dropped while it waits for a keyframe (the phone went
/// away) lets the stream it opened go.
#[tokio::test]
async fn a_dropped_request_holds_no_stream() {
    let main = camera(Some(PATTERN_480)).await;
    let sub = camera(Some(PATTERN_160)).await;
    let dir = temp_dir();
    let h = hub(&dir).await;
    let id = h
        .add(json!({
            "brand": "rtsp", "host": "", "username": USER, "password": PASS,
            "mainUrl": main.url("/live"), "subUrl": sub.url("/live"),
        }))
        .await;
    // Main's camera is gone: a picture of it waits.
    drop(main);
    h.camera_until(&id, "online", |c| c["status"] == "online").await;
    let main_source = h.source(&id, StreamId::Main);
    let waited = tokio::time::timeout(Duration::from_millis(500), h.snapshot(&id, "main")).await;
    assert!(waited.is_err(), "still waiting for main's keyframe");
    assert_eq!(main_source.users(), 0, "the dropped request holds nothing");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn an_h265_camera_has_no_pictures() {
    let cam = camera(None).await;
    let dir = temp_dir();
    let h = hub(&dir).await;
    let id = h
        .add(json!({ "brand": "rtsp", "host": "", "username": USER, "password": PASS, "mainUrl": cam.url("/live") }))
        .await;
    let c = h.camera_until(&id, "online", |c| c["status"] == "online").await;
    assert_eq!(c["streams"][0]["codec"], "h265");
    assert_eq!(c["capabilities"]["snapshot"], false, "{c}");
    let (status, body) = h.snapshot(&id, "sub").await;
    assert_eq!((status, code(&body).as_deref()), (StatusCode::CONFLICT, Some("unsupported")));
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn battery_and_maker_cloud_cameras_get_no_pictures_from_video() {
    let sub = camera(Some(PATTERN_480)).await;
    let dir = temp_dir();
    let h = hub(&dir).await;
    let battery = h
        .add_fake(
            "10.0.0.1",
            &sub,
            None,
            Asked {
                battery: true,
                ..Asked::default()
            },
        )
        .await;
    let cloud = h
        .add_fake(
            "10.0.0.2",
            &sub,
            None,
            Asked {
                cloud_video: true,
                ..Asked::default()
            },
        )
        .await;
    for id in [&battery, &cloud] {
        let c = h.camera(id).await;
        assert_eq!(c["capabilities"]["snapshot"], false, "{c}");
        let (status, body) = h.snapshot(id, "sub").await;
        assert_eq!((status, code(&body).as_deref()), (StatusCode::CONFLICT, Some("unsupported")));
    }
    // Both open their streams only while someone watches: no picture
    // opened one.
    for id in [&battery, &cloud] {
        assert!(!h.source(id, StreamId::Sub).is_running(), "nothing woke {id}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn privacy_mode_refuses_a_picture_from_video() {
    let sub = camera(Some(PATTERN_480)).await;
    let dir = temp_dir();
    let h = hub(&dir).await;
    let id = h.add_fake("10.0.0.3", &sub, None, Asked::default()).await;
    assert_eq!(h.camera(&id).await["capabilities"]["snapshot"], true);
    let (status, jpeg) = h.snapshot(&id, "sub").await;
    assert_eq!((status, jpeg_size(&jpeg)), (StatusCode::OK, Some((480, 270))));

    let (status, body) = h
        .call(Method::PUT, &format!("/v1/cameras/{id}/privacy"), Some(json!({ "on": true })))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(h.source(&id, StreamId::Sub).is_private());
    // Past the cache's 2 s: nothing from the cache either.
    tokio::time::sleep(Duration::from_millis(2100)).await;
    let (status, body) = h.snapshot(&id, "sub").await;
    assert_eq!((status, code(&body).as_deref()), (StatusCode::CONFLICT, Some("privacy")));
    // The picture code alone refuses a private stream too.
    let r = camstead_hub::pictures::picture(&h.state.engine, &id, &[StreamId::Sub], None).await;
    assert!(matches!(r, Err(camstead_hub::pictures::Failed::Private)), "{r:?}");
    assert_eq!(*h.driver_snapshots.lock().unwrap(), 0, "never the driver's");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn an_event_saves_a_picture_from_video() {
    let sub = camera(Some(PATTERN_480)).await;
    let dir = temp_dir();
    let h = hub(&dir).await;
    let id = h.add_fake("10.0.0.4", &sub, None, Asked::default()).await;
    h.camera_until(&id, "online", |c| c["status"] == "online").await;
    for _ in 0..100 {
        if h.events.receiver_count() > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    h.events.send(DriverEvent::Detections(BTreeSet::from([Detection::Person]))).unwrap();
    let mut event = None;
    for _ in 0..100 {
        let (_, events) = h.call(Method::GET, "/v1/events", None).await;
        if let Some(e) = events["events"]
            .as_array()
            .and_then(|a| a.first())
            .filter(|e| e["hasSnapshot"] == true)
        {
            event = Some(e["id"].as_str().unwrap().to_string());
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let event = event.expect("an event with its picture");
    let (status, jpeg) = h.request(Method::GET, &format!("/v1/events/{event}/snapshot"), None).await;
    assert_eq!((status, jpeg_size(&jpeg)), (StatusCode::OK, Some((480, 270))));
    assert_eq!(*h.driver_snapshots.lock().unwrap(), 0, "never the driver's");
    h.events.send(DriverEvent::Detections(BTreeSet::new())).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn a_camera_with_its_own_picture_keeps_it() {
    let sub = camera(Some(PATTERN_480)).await;
    let dir = temp_dir();
    let h = hub(&dir).await;
    let id = h
        .add_fake(
            "10.0.0.5",
            &sub,
            None,
            Asked {
                own_snapshot: true,
                ..Asked::default()
            },
        )
        .await;
    assert_eq!(h.camera(&id).await["capabilities"]["snapshot"], true);
    h.camera_until(&id, "online", |c| c["status"] == "online").await;
    let (status, jpeg) = h.snapshot(&id, "sub").await;
    assert_eq!((status, jpeg.as_slice()), (StatusCode::OK, OWN_JPEG));
    assert_eq!(*h.driver_snapshots.lock().unwrap(), 1);
    // Its events too.
    for _ in 0..100 {
        if h.events.receiver_count() > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    h.events.send(DriverEvent::Detections(BTreeSet::from([Detection::Person]))).unwrap();
    for _ in 0..100 {
        if *h.driver_snapshots.lock().unwrap() == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(*h.driver_snapshots.lock().unwrap(), 2, "the event's picture is the camera's own");
    let _ = std::fs::remove_dir_all(&dir);
}

/// ADR 0039, "One stream at a time": while HD is watched the picture comes
/// from main, and sub is never opened beside it.
#[tokio::test]
async fn a_single_stream_camera_is_never_given_a_second_stream() {
    let main = camera(Some(PATTERN_480)).await;
    let sub = camera(Some(PATTERN_160)).await;
    let dir = temp_dir();
    let h = hub(&dir).await;
    let id = h
        .add_fake(
            "10.0.0.6",
            &sub,
            Some(&main),
            Asked {
                single_stream: true,
                ..Asked::default()
            },
        )
        .await;
    h.camera_until(&id, "online", |c| c["status"] == "online").await;
    let (sub_src, main_src) = (h.source(&id, StreamId::Sub), h.source(&id, StreamId::Main));
    // Nobody watches HD: the picture is sub's, and main stays closed.
    let (status, jpeg) = h.snapshot(&id, "main").await;
    assert_eq!((status, jpeg_size(&jpeg)), (StatusCode::OK, Some((160, 90))));
    assert!(!main_src.is_running(), "a picture doesn't swap the streams");

    // HD is watched (as a viewer holds it): sub pauses.
    main_src.acquire();
    main_src.start();
    for _ in 0..50 {
        if !sub_src.is_running() && !main_src.gop().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(!sub_src.is_running(), "sub paused for HD");
    tokio::time::sleep(Duration::from_millis(2100)).await;
    let (status, jpeg) = h.snapshot(&id, "sub").await;
    assert_eq!((status, jpeg_size(&jpeg)), (StatusCode::OK, Some((480, 270))), "from main");
    assert_eq!(sub_src.users(), 0, "sub wasn't held");
    assert!(!sub_src.is_running(), "nor opened beside HD");
    assert!(main_src.is_running(), "HD went on");
    main_src.release();
    let _ = std::fs::remove_dir_all(&dir);
}

// ---- the hub's own zones (ADR 0112)

/// The mean of a JPEG's pixels (all channels) over `[x0, x1)` of its width,
/// every row.
fn mean_over(jpeg: &[u8], x0: f64, x1: f64) -> f64 {
    use zune_jpeg::zune_core::bytestream::ZCursor;
    use zune_jpeg::zune_core::colorspace::ColorSpace;
    use zune_jpeg::zune_core::options::DecoderOptions;
    let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut d = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(jpeg), options);
    let rgb = d.decode().expect("a JPEG");
    let info = d.info().unwrap();
    let (w, h) = (usize::from(info.width), usize::from(info.height));
    let (a, b) = ((x0 * w as f64) as usize, (x1 * w as f64) as usize);
    let mut sum = 0u64;
    for y in 0..h {
        for x in a..b {
            for c in 0..3 {
                sum += u64::from(rgb[(y * w + x) * 3 + c]);
            }
        }
    }
    sum as f64 / ((b - a) * h * 3) as f64
}

fn all_cells(on: char) -> String {
    std::iter::repeat_n(on, 32 * 18).collect()
}

fn left_half_cells() -> String {
    (0..18).flat_map(|_| (0..32).map(|c| if c < 16 { '1' } else { '0' })).collect()
}

#[tokio::test]
async fn hub_privacy_zones_black_out_the_hubs_pictures() {
    let sub = camera(Some(PATTERN_480)).await;
    let dir = temp_dir();
    let h = hub(&dir).await;
    let id = h.add_fake("10.0.0.7", &sub, None, Asked::default()).await;
    h.camera_until(&id, "online", |c| c["status"] == "online").await;
    let path = format!("/v1/cameras/{id}/hub-zones");

    // Never set: motion zones off, every cell on, no privacy zones.
    let (status, zones) = h.call(Method::GET, &path, None).await;
    assert_eq!(status, StatusCode::OK, "{zones}");
    assert_eq!(zones["motion"]["enabled"], false);
    assert_eq!(zones["motion"]["sensitivity"], 5);
    assert_eq!(zones["motion"]["zone"]["cells"], all_cells('1'));
    assert_eq!(zones["privacy"]["areas"], json!([]));
    assert_eq!(zones["maxPrivacyZones"], 8);
    assert_eq!(zones["status"]["motion"], "off");

    let (status, before) = h.snapshot(&id, "sub").await;
    assert_eq!(status, StatusCode::OK);
    assert!(mean_over(&before, 0.0, 0.5) > 40.0, "testsrc2 isn't black");

    // The left half hidden.
    let area = json!({ "x": 0.0, "y": 0.0, "width": 0.5, "height": 1.0 });
    let (status, zones) = h
        .call(
            Method::PUT,
            &path,
            Some(json!({ "revision": zones["revision"], "privacy": { "enabled": true, "areas": [area] } })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{zones}");
    assert_eq!(zones["privacy"]["areas"][0]["width"], 0.5);
    let cam = h.camera(&id).await;
    assert_eq!(cam["privacyZones"][0]["width"], 0.5, "{cam}");
    // The cached picture went; the new one is black there, not elsewhere.
    let (status, after) = h.snapshot(&id, "sub").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(jpeg_size(&after), Some((480, 270)));
    assert!(mean_over(&after, 0.0, 0.49) < 3.0, "masked: {}", mean_over(&after, 0.0, 0.49));
    assert!(mean_over(&after, 0.52, 1.0) > 40.0, "the rest shows");

    // An event's picture is masked too.
    for _ in 0..100 {
        if h.events.receiver_count() > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    h.events.send(DriverEvent::Detections(BTreeSet::from([Detection::Person]))).unwrap();
    let mut event = None;
    for _ in 0..100 {
        let (_, events) = h.call(Method::GET, "/v1/events", None).await;
        if let Some(e) = events["events"]
            .as_array()
            .and_then(|a| a.first())
            .filter(|e| e["hasSnapshot"] == true)
        {
            event = Some(e["id"].as_str().unwrap().to_string());
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let event = event.expect("an event with its picture");
    let (status, jpeg) = h.request(Method::GET, &format!("/v1/events/{event}/snapshot"), None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(mean_over(&jpeg, 0.0, 0.49) < 3.0, "the event's picture is masked");
    h.events.send(DriverEvent::Detections(BTreeSet::new())).unwrap();

    // A stale revision, a bad grid, too many areas.
    let (status, body) = h
        .call(
            Method::PUT,
            &path,
            Some(json!({ "revision": "0000000000000000", "privacy": { "enabled": false, "areas": [] } })),
        )
        .await;
    assert_eq!(
        (status, body["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("setting_changed"))
    );
    let bad_grid = json!({ "revision": zones["revision"], "motion": { "enabled": true, "sensitivity": 5, "zone": { "cols": 32, "rows": 18, "cells": "101" } } });
    assert_eq!(h.call(Method::PUT, &path, Some(bad_grid)).await.0, StatusCode::BAD_REQUEST);
    let many = json!({ "revision": zones["revision"], "privacy": { "enabled": true, "areas": vec![area; 9] } });
    assert_eq!(h.call(Method::PUT, &path, Some(many)).await.0, StatusCode::BAD_REQUEST);

    // Kept: a new hub on the same data has them.
    drop(h);
    let h = hub(&dir).await;
    h.camera_until(&id, "online again", |c| c["status"] == "online").await;
    assert_eq!(h.camera(&id).await["privacyZones"][0]["width"], 0.5);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn hub_motion_zones_place_the_cameras_detections() {
    let sub = camera(Some(PATTERN_480)).await;
    let dir = temp_dir();
    let h = hub(&dir).await;
    let id = h.add_fake("10.0.0.8", &sub, None, Asked::default()).await;
    h.camera_until(&id, "online", |c| c["status"] == "online").await;
    for _ in 0..100 {
        if h.events.receiver_count() > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let path = format!("/v1/cameras/{id}/hub-zones");
    let (_, zones) = h.call(Method::GET, &path, None).await;
    let motion = json!({ "enabled": true, "sensitivity": 5, "zone": { "cols": 32, "rows": 18, "cells": left_half_cells() } });
    let (status, zones) = h
        .call(Method::PUT, &path, Some(json!({ "revision": zones["revision"], "motion": motion })))
        .await;
    assert_eq!(status, StatusCode::OK, "{zones}");
    // The hub watches its H.264 sub stream, on keyframes to start with.
    assert_eq!(zones["status"]["motion"], "keyframes", "{zones}");
    let cam = h.camera(&id).await;
    assert!(
        cam["capabilities"]["detections"].as_array().unwrap().contains(&json!("motion")),
        "the hub's own motion: {cam}"
    );

    let person = |left: u16| {
        DriverEvent::Positions(vec![camstead_core::hub_zones::Position {
            kind: Detection::Person,
            x: left,
            y: 2000,
            width: 1500,
            height: 6000,
            score: Some(90),
        }])
    };
    // In the right half: not counted.
    h.events.send(person(7000)).unwrap();
    h.events.send(DriverEvent::Detections(BTreeSet::from([Detection::Person]))).unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_ne!(h.camera(&id).await["activity"]["person"], true, "outside the zone");
    // Walks into the left half: counted.
    h.events.send(person(1000)).unwrap();
    h.camera_until(&id, "a person in the zone", |c| c["activity"]["person"] == true)
        .await;
    // The camera ends it.
    h.events.send(DriverEvent::Detections(BTreeSet::new())).unwrap();
    h.camera_until(&id, "all clear", |c| c["activity"]["person"] == false).await;

    // Zones off: the camera's detections as they come, boxes or not.
    let (_, zones) = h.call(Method::GET, &path, None).await;
    let off = json!({ "enabled": false, "sensitivity": 5, "zone": { "cols": 32, "rows": 18, "cells": left_half_cells() } });
    let (status, zones) = h
        .call(Method::PUT, &path, Some(json!({ "revision": zones["revision"], "motion": off })))
        .await;
    assert_eq!((status, zones["status"]["motion"].as_str()), (StatusCode::OK, Some("off")));
    h.events.send(person(7000)).unwrap();
    h.events.send(DriverEvent::Detections(BTreeSet::from([Detection::Person]))).unwrap();
    h.camera_until(&id, "a person anywhere", |c| c["activity"]["person"] == true).await;
    h.events.send(DriverEvent::Detections(BTreeSet::new())).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn an_h265_camera_has_no_hub_motion_detection() {
    let sub = camera(None).await;
    let dir = temp_dir();
    let h = hub(&dir).await;
    let id = h.add_fake("10.0.0.9", &sub, None, Asked::default()).await;
    h.camera_until(&id, "online", |c| c["status"] == "online").await;
    let path = format!("/v1/cameras/{id}/hub-zones");
    let (_, zones) = h.call(Method::GET, &path, None).await;
    let motion = json!({ "enabled": true, "sensitivity": 5, "zone": { "cols": 32, "rows": 18, "cells": all_cells('1') } });
    h.call(Method::PUT, &path, Some(json!({ "revision": zones["revision"], "motion": motion })))
        .await;
    let mut last = Value::Null;
    for _ in 0..100 {
        last = h.call(Method::GET, &path, None).await.1;
        if last["status"]["motion"] == "unavailable" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(last["status"], json!({ "motion": "unavailable", "reason": "h265" }), "{last}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A white box moving over SMPTE bars with sensor noise (1–4 s of every
/// 10), 640 × 360 at 15 fps, a keyframe every 2 s: ffmpeg's, or `None`
/// without ffmpeg.
fn moving_box() -> Option<Vec<u8>> {
    let dir = temp_dir();
    std::fs::create_dir_all(&dir).ok()?;
    let out = dir.join("box.h264");
    let graph = "smptehdbars=s=640x360:r=15,noise=alls=6:allf=t[bg];color=c=white:s=48x48:r=15[box];\
        [bg][box]overlay=x='if(between(t,1,4),20+(t-1)*66,-100)':y=150:shortest=1[v]";
    let status = std::process::Command::new("ffmpeg")
        .args([
            "-nostdin",
            "-loglevel",
            "error",
            "-y",
            "-filter_complex",
            graph,
            "-map",
            "[v]",
            "-t",
            "10",
        ])
        .args([
            "-c:v", "libx264", "-preset", "veryfast", "-g", "30", "-bf", "0", "-pix_fmt", "yuv420p",
        ])
        .arg(&out)
        .status()
        .ok()?;
    let data = status.success().then(|| std::fs::read(&out).ok()).flatten();
    let _ = std::fs::remove_dir_all(&dir);
    data
}

/// The hub's own detector, end to end: a plain camera with no events of
/// its own shows motion when something moves in its video.
#[tokio::test]
async fn the_hub_sees_motion_in_a_cameras_video() {
    let Some(video) = moving_box() else {
        eprintln!("no ffmpeg: the hub's motion detection wasn't run");
        return;
    };
    let sub = camera(Some(&video)).await;
    let dir = temp_dir();
    let h = hub(&dir).await;
    let id = h.add_fake("10.0.0.10", &sub, None, Asked::default()).await;
    h.camera_until(&id, "online", |c| c["status"] == "online").await;
    let path = format!("/v1/cameras/{id}/hub-zones");
    let (_, zones) = h.call(Method::GET, &path, None).await;
    let motion = json!({ "enabled": true, "sensitivity": 7, "zone": { "cols": 32, "rows": 18, "cells": all_cells('1') } });
    let (status, _) = h
        .call(Method::PUT, &path, Some(json!({ "revision": zones["revision"], "motion": motion })))
        .await;
    assert_eq!(status, StatusCode::OK);
    let mut seen = false;
    for _ in 0..300 {
        if h.camera(&id).await["activity"]["motion"] == true {
            seen = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let (_, zones) = h.call(Method::GET, &path, None).await;
    assert!(seen, "motion within 30 s: {zones}");
    assert!(
        matches!(zones["status"]["motion"].as_str(), Some("keyframes" | "pixels")),
        "{zones}"
    );
    // Only the right half watched: the box (in the left third) is ignored
    // for a whole loop of the video (15 s at the fake's 10 fps).
    let right: String = left_half_cells().chars().map(|c| if c == '1' { '0' } else { '1' }).collect();
    let motion = json!({ "enabled": true, "sensitivity": 7, "zone": { "cols": 32, "rows": 18, "cells": right } });
    let (status, _) = h
        .call(Method::PUT, &path, Some(json!({ "revision": zones["revision"], "motion": motion })))
        .await;
    assert_eq!(status, StatusCode::OK);
    h.camera_until(&id, "motion ends", |c| c["activity"]["motion"] == false).await;
    for _ in 0..160 {
        assert_ne!(h.camera(&id).await["activity"]["motion"], true, "motion outside the zone");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let _ = std::fs::remove_dir_all(&dir);
}
