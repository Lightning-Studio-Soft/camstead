//! The free local AI end to end (ADR 0113), with the real models: the
//! owner turns it on, the models download from a mirror (checked by size
//! and SHA-256), a camera that only says "motion" gets `pet` and `person`
//! events from what the hub sees in its pictures, with labels, boxes and
//! a caption; the alert names the dog; search finds events by words and by
//! picture; the hub's kinds end on their own.
//!
//! The pictures are CC0 photos of public places
//! (`camstead-ai/tests/fixtures`). The models are big and not in git:
//! `CAMSTEAD_AI_TEST_MODELS` names a folder with them as `ai_probe` names
//! them (`yolox_tiny.onnx`, `clip_vision_q.onnx`, …); without it the test
//! says so and passes.

use std::collections::{BTreeSet, HashMap};
use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use camstead_core::api::*;
use camstead_core::clock::SystemClock;
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, DriverInfo, StreamSource};
use camstead_hub::net::Interfaces;
use camstead_hub::state::AppState;
use camstead_hub::{HubOptions, api};
use futures::StreamExt;
use futures::stream::BoxStream;
use serde_json::{Value, json};
use tokio::sync::broadcast;
use tower::ServiceExt;

const CAM: &str = "10.98.1.7";
const DOGS: &[u8] = include_bytes!("../../camstead-ai/tests/fixtures/dogs.jpg");
const TRUCK: &[u8] = include_bytes!("../../camstead-ai/tests/fixtures/truck.jpg");

/// The mirror's `<model id>/<file>` → the file's name in the test folder.
const FILES: &[(&str, &str, &str)] = &[
    ("yolox-tiny", "model.onnx", "yolox_tiny.onnx"),
    ("clip-vit-b32", "vision.onnx", "clip_vision_q.onnx"),
    ("clip-vit-b32", "text.onnx", "clip_text_q.onnx"),
    ("clip-vit-b32", "vocab.json", "clip_vocab.json"),
    ("clip-vit-b32", "merges.txt", "clip_merges.txt"),
    ("vit-gpt2", "encoder.onnx", "cap_encoder_q.onnx"),
    ("vit-gpt2", "decoder.onnx", "cap_decoder_q.onnx"),
    ("vit-gpt2", "vocab.json", "cap_vocab.json"),
];

// ---- a camera that only says "motion", whose picture the test picks

struct Scene {
    picture: &'static [u8],
}

struct FakeFactory {
    events: broadcast::Sender<DriverEvent>,
    scene: Arc<Mutex<Scene>>,
}

struct FakeCamera {
    events: broadcast::Sender<DriverEvent>,
    scene: Arc<Mutex<Scene>>,
}

#[async_trait]
impl DriverFactory for FakeFactory {
    fn brand(&self) -> &'static str {
        "fake"
    }
    async fn connect(&self, req: &ConnectRequest) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
        let info = DriverInfo {
            name: "Beach".into(),
            model: Some("Motion only".into()),
            firmware: None,
            serial: Some("SERIAL-AI".into()),
            capabilities: Capabilities {
                snapshot: true,
                detections: vec![Detection::Motion],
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
        Ok((self.restore(&req.host, &req.username, &req.password, &json!({}))?, info))
    }
    fn restore(&self, _host: &str, _user: &str, _password: &str, _x: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        Ok(Arc::new(FakeCamera {
            events: self.events.clone(),
            scene: Arc::clone(&self.scene),
        }))
    }
}

#[async_trait]
impl CameraDriver for FakeCamera {
    fn host(&self) -> &str {
        CAM
    }
    fn stream_source(&self, stream: StreamId) -> StreamSource {
        StreamSource {
            url: format!("rtsp://127.0.0.1:9/{}", stream.as_str()),
            username: "u".into(),
            password: "p".into(),
        }
    }
    async fn snapshot(&self, _stream: StreamId) -> Result<bytes::Bytes, DriverError> {
        Ok(bytes::Bytes::from_static(self.scene.lock().unwrap().picture))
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
}

// ---- the hub

struct Harness {
    state: AppState,
    app: Router,
    events: broadcast::Sender<DriverEvent>,
    scene: Arc<Mutex<Scene>>,
    alerts: Arc<Mutex<Vec<(Detection, String)>>>,
    dir: PathBuf,
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

async fn harness() -> Harness {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let dir = std::env::temp_dir().join(format!("camstead-local-ai-test-{}", camstead_core::ids::new_id()));
    let (events, _) = broadcast::channel(16);
    let scene = Arc::new(Mutex::new(Scene { picture: DOGS }));
    let alerts = Arc::new(Mutex::new(Vec::new()));
    let a = Arc::clone(&alerts);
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
        clock: Arc::new(SystemClock),
        factories: vec![Arc::new(FakeFactory {
            events: events.clone(),
            scene: Arc::clone(&scene),
        })],
        notifier: Arc::new(move |_: &Camera, ev: &Event| {
            a.lock().unwrap().push((ev.kind, camstead_alerts::push::event_title(ev)));
        }),
        cloud_url: None,
        no_cloud: true,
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
    Harness {
        state,
        app,
        events,
        scene,
        alerts,
        dir,
    }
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
        let bytes = axum::body::to_bytes(resp.into_body(), 1 << 22).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    async fn owner(&self) -> String {
        let link = api::next_pairing_code(&self.state).unwrap().uri;
        let code = link.split("&c=").nth(1).unwrap().split('&').next().unwrap().to_string();
        let (status, body) = self
            .call(
                Method::POST,
                "/v1/pair",
                None,
                Some(json!({ "code": code, "deviceName": "Owner", "platform": "android" })),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body["token"].as_str().unwrap().into()
    }

    async fn events(&self, token: &str) -> Vec<Value> {
        let (status, page) = self.call(Method::GET, "/v1/events?limit=200", Some(token), None).await;
        assert_eq!(status, StatusCode::OK, "{page}");
        page["events"].as_array().unwrap().clone()
    }

    async fn search(&self, token: &str, q: &str) -> Value {
        let (status, body) = self
            .call(
                Method::GET,
                &format!("/v1/events/search?q={}", q.replace(' ', "%20")),
                Some(token),
                None,
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }

    fn detections(&self, kinds: &[Detection]) {
        self.events
            .send(DriverEvent::Detections(kinds.iter().copied().collect::<BTreeSet<_>>()))
            .unwrap();
    }
}

async fn eventually(what: &str, secs: u64, mut ok: impl AsyncFnMut() -> bool) {
    let until = tokio::time::Instant::now() + Duration::from_secs(secs);
    while tokio::time::Instant::now() < until {
        if ok().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("timed out waiting for {what}");
}

/// Serves the test folder's models as `<id>/<file>`.
async fn mirror(models: PathBuf) -> String {
    let names: HashMap<String, PathBuf> = FILES
        .iter()
        .map(|(id, file, local)| (format!("/{id}/{file}"), models.join(local)))
        .collect();
    let app = Router::new().fallback(move |uri: axum::http::Uri| {
        let path = names.get(uri.path()).cloned();
        async move {
            match path {
                Some(p) => (StatusCode::OK, tokio::fs::read(p).await.unwrap()),
                None => (StatusCode::NOT_FOUND, Vec::new()),
            }
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

fn kinds(events: &[Value]) -> BTreeSet<String> {
    events.iter().map(|e| e["kind"].as_str().unwrap().to_string()).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_hub_sees_a_dog_names_it_finds_it_and_lets_it_go() {
    let Some(models) = std::env::var_os("CAMSTEAD_AI_TEST_MODELS").map(PathBuf::from) else {
        eprintln!("CAMSTEAD_AI_TEST_MODELS isn't set: the local AI end-to-end test needs the models (see the file's top)");
        return;
    };
    let url = mirror(models).await;
    // SAFETY: the only test in this binary, before the hub (and its threads) starts.
    unsafe { std::env::set_var("CAMSTEAD_AI_MIRROR", &url) };
    let h = harness().await;
    let owner = h.owner().await;
    let (status, cam) = h
        .call(
            Method::POST,
            "/v1/cameras",
            Some(&owner),
            Some(json!({ "host": CAM, "username": "admin", "password": "pw-123456" })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{cam}");
    let cam_id = cam["id"].as_str().unwrap().to_string();
    eventually("the camera online", 10, async || {
        h.state.cameras.get(&cam_id).is_ok_and(|c| c.status == CameraStatus::Online)
    })
    .await;

    // Off until the owner turns it on; this machine runs all three.
    let (status, ai) = h.call(Method::GET, "/v1/ai", Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK, "{ai}");
    assert_eq!(ai["tier"], "desktop", "{ai}");
    assert!(
        ai["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["on"] == false && t["state"] == "absent")
    );
    // Before it's on, a search goes by words and finds nothing.
    assert_eq!(h.search(&owner, "dog").await, json!({ "by": "words", "results": [] }));

    let (status, ai) = h
        .call(
            Method::PUT,
            "/v1/ai",
            Some(&owner),
            Some(json!({ "detection": true, "search": true, "captions": true })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{ai}");
    eventually("the models downloaded and checked", 120, async || {
        let (_, ai) = h.call(Method::GET, "/v1/ai", Some(&owner), None).await;
        assert!(ai["tasks"].as_array().unwrap().iter().all(|t| t["state"] != "failed"), "{ai}");
        ai["tasks"].as_array().unwrap().iter().all(|t| t["state"] == "ready")
    })
    .await;
    let models_dir = h.dir.join("models");
    assert!(models_dir.join("yolox-tiny/model.onnx").exists());
    assert!(!models_dir.join("yolox-tiny/model.onnx.part").exists());

    // The camera says motion; the hub sees a dog and a man in its picture.
    h.detections(&[Detection::Motion]);
    eventually("pet and person events from the hub", 60, async || {
        let k = kinds(&h.events(&owner).await);
        k.contains("pet") && k.contains("person")
    })
    .await;
    let events = h.events(&owner).await;
    let pet = events.iter().find(|e| e["kind"] == "pet").unwrap();
    assert_eq!(pet["ai"]["byHub"], true, "{pet}");
    assert_eq!(pet["ai"]["labels"][0], "dog", "{pet}");
    let b = &pet["ai"]["boxes"][0];
    assert_eq!(b["kind"], "pet");
    assert!(b["x"].as_u64().unwrap() + b["width"].as_u64().unwrap() <= 10_000);
    let motion = events.iter().find(|e| e["kind"] == "motion").unwrap();
    assert!(motion["ai"].get("byHub").is_none(), "the camera raised it: {motion}");
    // The alert says what it saw.
    assert!(
        h.alerts.lock().unwrap().contains(&(Detection::Pet, "Dog".to_string())),
        "{:?}",
        h.alerts.lock().unwrap()
    );

    // Each event's picture is looked at: labels, then a caption.
    let motion_id = motion["id"].as_str().unwrap().to_string();
    eventually("the motion event's labels and caption", 120, async || {
        let e = h.events(&owner).await.into_iter().find(|e| e["id"] == motion_id.as_str()).unwrap();
        let labels: Vec<&str> = e["ai"]["labels"]
            .as_array()
            .map(|l| l.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        labels.contains(&"dog") && e["ai"]["caption"].as_str().is_some_and(|c| !c.is_empty())
    })
    .await;
    let e = h.events(&owner).await.into_iter().find(|e| e["id"] == motion_id.as_str()).unwrap();
    println!("caption: {}", e["ai"]["caption"]);

    // The camera calms down; the hub's kinds end 10 s after it last saw them.
    h.detections(&[]);
    eventually("every event ended", 40, async || {
        h.events(&owner).await.iter().all(|e| !e["endedAt"].is_null())
    })
    .await;

    // A truck drives in.
    h.scene.lock().unwrap().picture = TRUCK;
    h.detections(&[Detection::Motion]);
    eventually("a vehicle event", 60, async || kinds(&h.events(&owner).await).contains("vehicle")).await;
    h.detections(&[]);
    let truck_events: Vec<String> = h
        .events(&owner)
        .await
        .into_iter()
        .filter(|e| {
            e["ai"]["labels"]
                .as_array()
                .is_some_and(|l| l.iter().any(|x| x == "truck" || x == "car"))
        })
        .map(|e| e["id"].as_str().unwrap().to_string())
        .collect();
    assert!(!truck_events.is_empty());
    eventually("the truck pictures embedded", 60, async || {
        let r = h.search(&owner, "an orange pickup truck").await;
        r["results"].as_array().is_some_and(|r| r.len() >= truck_events.len())
    })
    .await;

    // Search by picture: the words pick the right events first.
    let r = h.search(&owner, "an orange pickup truck").await;
    assert_eq!(r["by"], "pictures", "{r}");
    let first = r["results"][0]["event"]["id"].as_str().unwrap();
    assert!(truck_events.iter().any(|t| t == first), "{r}");
    let r = h.search(&owner, "a dog on a beach").await;
    let first = r["results"][0]["event"]["id"].as_str().unwrap();
    assert!(!truck_events.iter().any(|t| t == first), "{r}");
    assert!(
        r["results"][0]["event"]["ai"]["labels"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l == "dog"),
        "{r}"
    );

    // Search off: by words, from the labels and captions.
    let (status, _) = h.call(Method::PUT, "/v1/ai", Some(&owner), Some(json!({ "search": false }))).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!models_dir.join("clip-vit-b32").exists(), "its model is deleted");
    let r = h.search(&owner, "dog").await;
    assert_eq!(r["by"], "words", "{r}");
    assert!(!r["results"].as_array().unwrap().is_empty(), "{r}");
    assert!(
        r["results"]
            .as_array()
            .unwrap()
            .iter()
            .all(|x| !truck_events.iter().any(|t| x["event"]["id"] == t.as_str()))
    );

    // The work it did, and nothing left waiting.
    let (_, ai) = h.call(Method::GET, "/v1/ai", Some(&owner), None).await;
    assert!(ai["queue"]["analysed"].as_u64().unwrap() >= 4, "{ai}");
    println!("queue: {}", ai["queue"]);

    // Each task switched is a line of the activity log, by the owner, with
    // no camera (2026-12-05).
    let (_, log) = h.call(Method::GET, "/v1/audit?limit=100", Some(&owner), None).await;
    let mut switched: Vec<String> = log["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["action"] == "aiSwitched")
        .inspect(|e| assert!(e["subject"].is_null() && e["actor"] == "Owner", "{e}"))
        .map(|e| e["detail"].as_str().unwrap().to_string())
        .collect();
    switched.sort();
    assert_eq!(switched, ["captions on", "detection on", "search off", "search on"], "{log}");
}
