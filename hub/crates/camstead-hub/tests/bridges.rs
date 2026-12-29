//! Bridges through the hub's API (ADR 0074): servers of the owner's that
//! already hold cameras, and the remaining local protocols (ADR 0079 to
//! 0081), against their fakes. One test binary for all of them (each hub
//! test binary links the whole hub).
//!
//! - Home Assistant (ADR 0075): the catalog's entry (a token), a wrong
//!   token refused once, its cameras as channels, one added, online from
//!   its WebRTC, a person and a ring as events, a snapshot, nothing of the
//!   token outside the camera's password.
//! - Synology (0076), Frigate (0077), Blue Iris (0078): the preset, a wrong
//!   password once, the channels, one added and playing, an event.
//! - Kasa (0079): the preset, a wrong TP-Link password once, the camera
//!   added and playing through its own stream.
//! - DoorBird (0080): the preset, a wrong password once, the door station
//!   added and playing, a press as a visitor, motion, never the door.
//! - ESeeCloud and dvr163 (0081): the preset, a wrong password once, a
//!   recorder's inputs as channels, one added and playing.

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use camstead_core::api::*;
use camstead_core::clock::SystemClock;
use camstead_core::driver::DriverFactory;
use camstead_hub::cameras::Notifier;
use camstead_hub::net::Interfaces;
use camstead_hub::state::AppState;
use camstead_hub::{HubOptions, api};
use serde_json::{Value, json};
use tower::ServiceExt;

struct Hub {
    state: AppState,
    app: Router,
    owner: String,
}

async fn hub(dir: &std::path::Path, factories: Vec<Arc<dyn DriverFactory>>) -> Hub {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let notifier: Notifier = Arc::new(|_: &Camera, _: &Event| {});
    let mut factories = factories;
    factories.push(Arc::new(camstead_rtsp::RtspFactory));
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
    };
    h.owner = h.pair("Owner").await;
    h
}

impl Hub {
    async fn call(&self, method: Method, path: &str, body: Option<Value>) -> (StatusCode, Value) {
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
        let what = format!("{} {}", req.method(), req.uri());
        let resp = tokio::time::timeout(Duration::from_secs(40), self.app.clone().oneshot(req))
            .await
            .unwrap_or_else(|_| panic!("{what} took over 40 s"))
            .unwrap();
        let status = resp.status();
        let bytes = axum::body::to_bytes(resp.into_body(), 1 << 22).await.unwrap();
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
        serde_json::from_slice::<Value>(&bytes).unwrap()["token"]
            .as_str()
            .unwrap()
            .to_string()
    }

    async fn camera_until(&self, id: &str, what: &str, secs: u64, ok: impl Fn(&Value) -> bool) -> Value {
        for _ in 0..secs * 10 {
            let (_, c) = self.call(Method::GET, &format!("/v1/cameras/{id}"), None).await;
            if ok(&c) {
                return c;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("{what}: {}", self.call(Method::GET, &format!("/v1/cameras/{id}"), None).await.1);
    }

    async fn kinds(&self, id: &str) -> Vec<String> {
        let (_, v) = self.call(Method::GET, &format!("/v1/events?cameraId={id}"), None).await;
        let mut kinds: Vec<String> = v["events"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .filter_map(|e| e["kind"].as_str().map(str::to_string))
            .collect();
        kinds.sort();
        kinds.dedup();
        kinds
    }

    async fn kinds_until(&self, id: &str, kind: &str, secs: u64) {
        for _ in 0..secs * 10 {
            if self.kinds(id).await.iter().any(|k| k == kind) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("no {kind} event: {:?}", self.kinds(id).await);
    }

    /// The preset in the catalog's brand `brand`.
    async fn preset(&self, brand: &str, id: &str) -> Value {
        let (_, catalog) = self.call(Method::GET, "/v1/catalog", None).await;
        catalog["brands"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["name"] == brand)
            .unwrap_or_else(|| panic!("{brand} listed"))["presets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == id)
            .unwrap_or_else(|| panic!("{id} listed"))
            .clone()
    }

    fn info_json(&self, id: &str) -> String {
        self.state.store.camera(id).unwrap().unwrap().info_json
    }
}

fn temp_dir(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("camstead-{name}-test-{}", camstead_core::ids::new_id()))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn home_assistant_through_the_hub() {
    use camstead_homeassistant::fake::{FakeHa, Options};
    let fake = FakeHa::start(Options::default()).await;
    let token = fake.token();
    let dir = temp_dir("ha");
    let h = hub(&dir, vec![Arc::new(camstead_homeassistant::HaFactory::default())]).await;
    let preset = h.preset("Home Assistant", "home-assistant").await;
    assert_eq!(
        (preset["driver"].as_str(), preset["apiKey"].as_bool(), preset["token"].as_bool()),
        (Some("homeassistant"), Some(true), Some(true))
    );
    let add = |t: &str, channel: Option<u8>| {
        let mut v = json!({ "preset": "home-assistant", "host": fake.host(), "username": "api-key", "password": t });
        if let Some(c) = channel {
            v["channel"] = json!(c);
        }
        v
    };
    for _ in 0..2 {
        let (status, e) = h.call(Method::POST, "/v1/cameras", Some(add("wrong-token", None))).await;
        assert_eq!(
            (status, e["error"]["code"].as_str()),
            (StatusCode::CONFLICT, Some("camera_auth_failed")),
            "{e}"
        );
    }
    assert_eq!(fake.stats().refused, 1, "one wrong login reached Home Assistant");
    let (status, e) = h.call(Method::POST, "/v1/cameras", Some(add(&token, None))).await;
    assert_eq!(
        (status, e["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("choose_channel")),
        "{e}"
    );
    let device = &e["error"]["device"];
    assert_eq!((device["kind"].as_str(), device["name"].as_str()), (Some("hub"), Some("Fake Home")));
    assert_eq!(device["channels"].as_array().unwrap().len(), 3);
    // The app adds a chosen channel with the driver's brand (from 0).
    let (status, cam) = h
        .call(
            Method::POST,
            "/v1/cameras",
            Some(json!({ "brand": "homeassistant", "host": fake.host(), "username": "api-key", "password": token, "channel": 0 })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{cam}");
    let id = cam["id"].as_str().unwrap().to_string();
    assert_eq!(
        (cam["name"].as_str(), cam["brand"].as_str()),
        (Some("Front door"), Some("homeassistant"))
    );
    assert_eq!(cam["capabilities"]["snapshot"], true);
    let info = h.info_json(&id);
    assert!(!info.contains(&token) && info.contains("camera.front_door"), "{info}");
    h.camera_until(&id, "online from Home Assistant's WebRTC", 20, |c| c["status"] == "online")
        .await;
    // The hub keeps its sub stream: Home Assistant's WebRTC session runs.
    for _ in 0..200 {
        if fake.stats().frames_sent > 20 && fake.stats().connected > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(fake.stats().frames_sent > 20, "{:?}", fake.stats());
    assert_eq!(fake.stats().offers, 1, "main and sub share one session");
    // A person, then a ring.
    fake.set_state("binary_sensor.front_door_person", "on");
    h.kinds_until(&id, "person", 10).await;
    fake.set_state("binary_sensor.front_door_person", "off");
    fake.ring("event.front_door_ding");
    h.kinds_until(&id, "visitor", 10).await;
    // A snapshot from Home Assistant.
    let req = Request::builder()
        .uri(format!("/v1/cameras/{id}/snapshot?stream=main"))
        .header("authorization", format!("Bearer {}", h.owner))
        .body(Body::empty())
        .unwrap();
    let resp = h.app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(fake.stats().refused, 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn synology_through_the_hub() {
    use camstead_rtsps::fake::{Codec, FakeCamera};
    use camstead_synology::fake::{FakeSynology, Options};
    const KEY: &str = "fa11fa11fa11fa11fa11fa11fa11fa11";
    let cam = FakeCamera::start(camstead_rtsps::fake::Options {
        plain: true,
        username: "camstead".into(),
        password: KEY.into(),
        streams: vec![("/Sms=1.unicast".into(), Codec::H264), ("/Sms=4.unicast".into(), Codec::H264)],
        ..camstead_rtsps::fake::Options::default()
    })
    .await;
    let nas = FakeSynology::start(Options {
        rtsp_port: cam.port(),
        fixed_key: Some(KEY.into()),
        ..Options::default()
    })
    .await;
    let dir = temp_dir("synology");
    let h = hub(&dir, vec![Arc::new(camstead_synology::SynologyFactory::default())]).await;
    let preset = h.preset("Synology", "synology-surveillance").await;
    assert_eq!(
        (preset["driver"].as_str(), preset["kind"].as_str()),
        (Some("synology"), Some("camera"))
    );
    let add = |password: &str, extra: Value| {
        let mut v = json!({ "host": nas.host(), "username": "camstead", "password": password });
        v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        v
    };
    for _ in 0..2 {
        let (status, e) = h
            .call(
                Method::POST,
                "/v1/cameras",
                Some(add("wrong", json!({ "preset": "synology-surveillance" }))),
            )
            .await;
        assert_eq!(
            (status, e["error"]["code"].as_str()),
            (StatusCode::CONFLICT, Some("camera_auth_failed")),
            "{e}"
        );
    }
    assert_eq!(nas.stats().refused, 1);
    let (_, e) = h
        .call(
            Method::POST,
            "/v1/cameras",
            Some(add("fake-dsm-password-0001", json!({ "preset": "synology-surveillance" }))),
        )
        .await;
    assert_eq!(e["error"]["code"], "choose_channel", "{e}");
    assert_eq!(e["error"]["device"]["kind"], "nvr");
    assert_eq!(e["error"]["device"]["channels"].as_array().unwrap().len(), 3);
    let (status, c) = h
        .call(
            Method::POST,
            "/v1/cameras",
            Some(add("fake-dsm-password-0001", json!({ "brand": "synology", "channel": 0 }))),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{c}");
    let id = c["id"].as_str().unwrap().to_string();
    let info = h.info_json(&id);
    assert!(!info.contains(KEY) && !info.contains("fake-dsm-password"), "{info}");
    h.camera_until(&id, "online from Surveillance Station", 20, |c| c["status"] == "online")
        .await;
    for _ in 0..100 {
        if cam.seen().plays > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(cam.seen().plays > 0 && nas.stats().live_paths >= 2, "{:?}", nas.stats());
    nas.motion(1, true);
    h.kinds_until(&id, "motion", 15).await;
    nas.motion(1, false);
    let req = Request::builder()
        .uri(format!("/v1/cameras/{id}/snapshot?stream=main"))
        .header("authorization", format!("Bearer {}", h.owner))
        .body(Body::empty())
        .unwrap();
    assert_eq!(h.app.clone().oneshot(req).await.unwrap().status(), StatusCode::OK);
    assert_eq!(nas.stats().refused, 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn frigate_through_the_hub() {
    use camstead_frigate::fake::{FakeFrigate, Options};
    use camstead_rtsps::fake::{Codec, FakeCamera};
    const PASS: &str = "fake-frigate-password-0001";
    let cam = FakeCamera::start(camstead_rtsps::fake::Options {
        plain: true,
        username: "go2rtc".into(),
        password: "fake-go2rtc-rtsp-0001".into(),
        streams: vec![("/front_door".into(), Codec::H264), ("/front_door_sub".into(), Codec::H264)],
        ..camstead_rtsps::fake::Options::default()
    })
    .await;
    let f = FakeFrigate::start(Options {
        rtsp_port: cam.port(),
        ..Options::default()
    })
    .await;
    let dir = temp_dir("frigate");
    let h = hub(&dir, vec![Arc::new(camstead_frigate::FrigateFactory::default())]).await;
    let preset = h.preset("Frigate", "frigate").await;
    assert_eq!(preset["driver"], "frigate");
    let add = |password: &str, extra: Value| {
        let mut v = json!({ "host": f.host(), "username": "viewer", "password": password });
        v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        v
    };
    for _ in 0..2 {
        let (_, e) = h
            .call(Method::POST, "/v1/cameras", Some(add("wrong", json!({ "preset": "frigate" }))))
            .await;
        assert_eq!(e["error"]["code"], "camera_auth_failed", "{e}");
    }
    assert_eq!(f.stats().refused, 1);
    let (_, e) = h
        .call(Method::POST, "/v1/cameras", Some(add(PASS, json!({ "preset": "frigate" }))))
        .await;
    assert_eq!(e["error"]["code"], "choose_channel", "{e}");
    assert_eq!(e["error"]["device"]["channels"].as_array().unwrap().len(), 4);
    let (status, c) = h
        .call(
            Method::POST,
            "/v1/cameras",
            Some(add(PASS, json!({ "brand": "frigate", "channel": 1 }))),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{c}");
    assert_eq!(c["name"], "Front door");
    let id = c["id"].as_str().unwrap().to_string();
    let info = h.info_json(&id);
    assert!(
        !info.contains(PASS) && !info.contains("fake-go2rtc") && !info.contains("eyJ"),
        "{info}"
    );
    h.camera_until(&id, "online from Frigate", 20, |c| c["status"] == "online").await;
    for _ in 0..100 {
        if cam.seen().plays > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(cam.seen().plays > 0);
    tokio::time::sleep(Duration::from_millis(300)).await;
    f.event("front_door", "person", "new");
    h.kinds_until(&id, "person", 15).await;
    f.event("front_door", "person", "end");
    assert_eq!(f.stats().refused, 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn blue_iris_through_the_hub() {
    use camstead_blueiris::fake::{FakeBlueIris, Options};
    use camstead_rtsps::fake::{Codec, FakeCamera};
    const PASS: &str = "fake-blueiris-password-0001";
    let cam = FakeCamera::start(camstead_rtsps::fake::Options {
        plain: true,
        username: "camstead".into(),
        password: PASS.into(),
        streams: vec![("/door".into(), Codec::H264)],
        ..camstead_rtsps::fake::Options::default()
    })
    .await;
    let bi = FakeBlueIris::start(Options::default()).await;
    let dir = temp_dir("blueiris");
    let factory = camstead_blueiris::BlueIrisFactory::new(camstead_blueiris::Options {
        rtsp_port: Some(cam.port()),
        ..camstead_blueiris::Options::default()
    });
    let h = hub(&dir, vec![Arc::new(factory)]).await;
    assert_eq!(h.preset("Blue Iris", "blue-iris").await["driver"], "blueiris");
    let add = |password: &str, extra: Value| {
        let mut v = json!({ "host": bi.host(), "username": "camstead", "password": password });
        v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        v
    };
    for _ in 0..2 {
        let (_, e) = h
            .call(Method::POST, "/v1/cameras", Some(add("wrong", json!({ "preset": "blue-iris" }))))
            .await;
        assert_eq!(e["error"]["code"], "camera_auth_failed", "{e}");
    }
    assert_eq!(bi.stats().refused, 1);
    let (_, e) = h
        .call(Method::POST, "/v1/cameras", Some(add(PASS, json!({ "preset": "blue-iris" }))))
        .await;
    assert_eq!(e["error"]["code"], "choose_channel", "{e}");
    assert_eq!(e["error"]["device"]["channels"].as_array().unwrap().len(), 3);
    let (status, c) = h
        .call(
            Method::POST,
            "/v1/cameras",
            Some(add(PASS, json!({ "brand": "blueiris", "channel": 0 }))),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{c}");
    let id = c["id"].as_str().unwrap().to_string();
    assert!(!h.info_json(&id).contains(PASS));
    h.camera_until(&id, "online from Blue Iris", 20, |c| c["status"] == "online").await;
    for _ in 0..100 {
        if cam.seen().plays > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(cam.seen().plays > 0);
    bi.alert("door", "person:91%");
    h.kinds_until(&id, "person", 15).await;
    assert_eq!((bi.stats().refused, bi.stats().bad_agents), (1, 0));
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn kasa_through_the_hub() {
    use camstead_kasa::fake::{FakeKasa, Options};
    use std::sync::atomic::Ordering;
    const PASS: &str = "fake-tp-link-password-0001";
    let fake = FakeKasa::start(Options::default()).await;
    let dir = temp_dir("kasa");
    let factory = camstead_kasa::KasaFactory::new(camstead_kasa::Options {
        ports: camstead_kasa::Ports {
            stream: fake.stream_port,
            info: fake.info_port,
        },
        ..camstead_kasa::Options::default()
    });
    let h = hub(&dir, vec![Arc::new(factory)]).await;
    assert_eq!(h.preset("TP-Link Kasa", "kasa").await["driver"], "kasa");
    let add = |password: &str| json!({ "preset": "kasa", "host": "127.0.0.1", "username": "owner@example.com", "password": password });
    for _ in 0..2 {
        let (_, e) = h.call(Method::POST, "/v1/cameras", Some(add("wrong"))).await;
        assert_eq!(e["error"]["code"], "camera_auth_failed", "{e}");
    }
    assert_eq!(fake.stats.refused.load(Ordering::Relaxed), 1);
    let (status, c) = h.call(Method::POST, "/v1/cameras", Some(add(PASS))).await;
    assert_eq!(status, StatusCode::CREATED, "{c}");
    assert_eq!((c["name"].as_str(), c["brand"].as_str()), (Some("Nursery"), Some("kasa")));
    let id = c["id"].as_str().unwrap().to_string();
    assert!(!h.info_json(&id).contains(PASS));
    assert_ne!(
        h.state.store.camera(&id).unwrap().unwrap().password,
        "",
        "the password is the camera's, sealed like any"
    );
    h.camera_until(&id, "online from its stream", 20, |c| c["status"] == "online").await;
    for _ in 0..100 {
        if fake.stats.parts.load(Ordering::Relaxed) > 20 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(fake.stats.parts.load(Ordering::Relaxed) > 20);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn doorbird_through_the_hub() {
    use camstead_doorbird::fake::{FakeDoorbird, Options};
    use camstead_rtsps::fake::{Codec, FakeCamera};
    const USER: &str = "abcdef0001";
    const PASS: &str = "fake-doorbird-password-0001";
    let cam = FakeCamera::start(camstead_rtsps::fake::Options {
        plain: true,
        username: USER.into(),
        password: PASS.into(),
        streams: vec![("/mpeg/media.amp".into(), Codec::H264)],
        audio: false,
        ..camstead_rtsps::fake::Options::default()
    })
    .await;
    let door = FakeDoorbird::start(Options::default()).await;
    let dir = temp_dir("doorbird");
    let factory = camstead_doorbird::DoorbirdFactory::new(camstead_doorbird::Options {
        ports: camstead_doorbird::Ports {
            http: door.port(),
            https: 1,
            rtsp: cam.port(),
        },
        timing: camstead_doorbird::Timing {
            pace: Duration::from_millis(100),
            ..camstead_doorbird::Timing::default()
        },
        ..camstead_doorbird::Options::default()
    });
    let h = hub(&dir, vec![Arc::new(factory)]).await;
    let preset = h.preset("DoorBird", "doorbird").await;
    assert_eq!(
        (preset["driver"].as_str(), preset["kind"].as_str()),
        (Some("doorbird"), Some("doorbell"))
    );
    let add = |password: &str| json!({ "preset": "doorbird", "host": "127.0.0.1", "username": USER, "password": password });
    for _ in 0..2 {
        let (_, e) = h.call(Method::POST, "/v1/cameras", Some(add("wrong"))).await;
        assert_eq!(e["error"]["code"], "camera_auth_failed", "{e}");
    }
    assert_eq!(door.stats().refused, 1);
    let (status, c) = h.call(Method::POST, "/v1/cameras", Some(add(PASS))).await;
    assert_eq!(status, StatusCode::CREATED, "{c}");
    assert_eq!(
        (c["brand"].as_str(), c["model"].as_str()),
        (Some("doorbird"), Some("DoorBird D1101V"))
    );
    assert_eq!(c["capabilities"]["talk"], true);
    let id = c["id"].as_str().unwrap().to_string();
    assert!(!h.info_json(&id).contains(PASS));
    h.camera_until(&id, "online from its RTSP", 20, |c| c["status"] == "online").await;
    for _ in 0..100 {
        if cam.seen().plays > 0 && door.stats().monitors > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(cam.seen().plays > 0);
    door.ring();
    h.kinds_until(&id, "visitor", 15).await;
    door.set_motion(true);
    h.kinds_until(&id, "motion", 15).await;
    assert!(door.stats().others.is_empty(), "{:?}", door.stats().others);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn bubble_through_the_hub() {
    use camstead_bubble::fake::{FakeBubble, Options};
    use std::sync::atomic::Ordering;
    const PASS: &str = "fake-bubble-0001";
    let fake = FakeBubble::start(Options::default()).await;
    let dir = temp_dir("bubble");
    let h = hub(&dir, vec![Arc::new(camstead_bubble::BubbleFactory::default())]).await;
    let preset = h.preset("ESeeCloud", "eseecloud").await;
    assert_eq!(
        (preset["driver"].as_str(), preset["defaultUser"].as_str()),
        (Some("bubble"), Some("admin"))
    );
    let add = |password: &str, extra: Value| {
        let mut v = json!({ "host": fake.host(), "username": "admin", "password": password });
        v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        v
    };
    for _ in 0..2 {
        let (_, e) = h
            .call(Method::POST, "/v1/cameras", Some(add("wrong", json!({ "preset": "eseecloud" }))))
            .await;
        assert_eq!(e["error"]["code"], "camera_auth_failed", "{e}");
    }
    assert_eq!(fake.stats.refused.load(Ordering::SeqCst), 1);
    let (_, e) = h
        .call(Method::POST, "/v1/cameras", Some(add(PASS, json!({ "preset": "eseecloud" }))))
        .await;
    assert_eq!(e["error"]["code"], "choose_channel", "{e}");
    assert_eq!(e["error"]["device"]["channels"].as_array().unwrap().len(), 4);
    let (status, c) = h
        .call(
            Method::POST,
            "/v1/cameras",
            Some(add(PASS, json!({ "brand": "bubble", "channel": 1 }))),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{c}");
    assert_eq!((c["brand"].as_str(), c["name"].as_str()), (Some("bubble"), Some("Channel 2")));
    let id = c["id"].as_str().unwrap().to_string();
    assert!(!h.info_json(&id).contains(PASS));
    h.camera_until(&id, "online from its stream", 20, |c| c["status"] == "online").await;
    for _ in 0..100 {
        if fake.stats.frames.load(Ordering::Relaxed) > 30 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(fake.stats.frames.load(Ordering::Relaxed) > 30);
    assert!(fake.opened().iter().all(|(ch, _)| *ch == 1 || *ch == 0));
    let _ = std::fs::remove_dir_all(&dir);
}
