//! Milestone XProtect through the hub's API (ADR 0098), against the fake
//! API Gateway over HTTPS: the `xprotect` preset, a wrong password once,
//! its cameras as channels, one added and playing from its warm sub
//! stream over WebRTC, a person and motion as events, a live picture, a
//! Windows user's camera, nothing of the login outside the camera's
//! password.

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
use camstead_media::SourceKey;
use camstead_xprotect::events::{MOTION_STARTED, MOTION_STOPPED};
use camstead_xprotect::fake::{FakeXprotect, Options, PASSWORD, PERSON_STARTED, PERSON_STOPPED, USER, WINDOWS_PASSWORD, WINDOWS_USER};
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
    h.owner = h.pair().await;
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
        let resp = tokio::time::timeout(Duration::from_secs(60), self.app.clone().oneshot(req))
            .await
            .expect("an answer in time")
            .unwrap();
        let status = resp.status();
        let bytes = axum::body::to_bytes(resp.into_body(), 1 << 22).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    async fn pair(&self) -> String {
        let uri = api::next_pairing_code(&self.state).unwrap().uri;
        let code = uri.split("&c=").nth(1).unwrap().split('&').next().unwrap().to_string();
        let req = Request::builder()
            .method(Method::POST)
            .uri("/v1/pair")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({ "code": code, "deviceName": "Owner", "platform": "android" }).to_string(),
            ))
            .unwrap();
        let resp = self.app.clone().oneshot(req).await.unwrap();
        let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap();
        serde_json::from_slice::<Value>(&bytes).unwrap()["token"]
            .as_str()
            .unwrap()
            .to_string()
    }

    async fn camera_until(&self, id: &str, what: &str, secs: u64, ok: impl Fn(&Value) -> bool) {
        for _ in 0..secs * 10 {
            let (_, c) = self.call(Method::GET, &format!("/v1/cameras/{id}"), None).await;
            if ok(&c) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("{what}: {}", self.call(Method::GET, &format!("/v1/cameras/{id}"), None).await.1);
    }

    async fn kind_until(&self, id: &str, kind: &str, secs: u64) {
        for _ in 0..secs * 10 {
            let (_, v) = self.call(Method::GET, &format!("/v1/events?cameraId={id}"), None).await;
            if v["events"].as_array().is_some_and(|a| a.iter().any(|e| e["kind"] == kind)) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let (_, v) = self.call(Method::GET, &format!("/v1/events?cameraId={id}"), None).await;
        panic!("no {kind} event: {v}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn xprotect_through_the_hub() {
    let fake = FakeXprotect::start(Options {
        tls: true,
        ..Options::default()
    })
    .await;
    let dir = std::env::temp_dir().join(format!("camstead-xprotect-test-{}", camstead_core::ids::new_id()));
    let factory = camstead_xprotect::XprotectFactory::new(camstead_xprotect::Options {
        timing: camstead_xprotect::api::Timing {
            pulse: Duration::from_secs(1),
            ..camstead_xprotect::api::Timing::default()
        },
        ..camstead_xprotect::Options::default()
    });
    let h = hub(&dir, vec![Arc::new(factory)]).await;
    let (_, catalog) = h.call(Method::GET, "/v1/catalog", None).await;
    let brand = catalog["brands"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["name"] == "Milestone")
        .expect("Milestone listed");
    let preset = brand["presets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "xprotect")
        .expect("its preset");
    assert_eq!(preset["driver"].as_str(), Some("xprotect"));
    let add = |user: &str, password: &str, channel: Option<u8>| {
        let mut v = json!({ "preset": "xprotect", "host": fake.host(), "username": user, "password": password });
        if let Some(c) = channel {
            v["channel"] = json!(c);
        }
        v
    };
    for _ in 0..2 {
        let (_, e) = h.call(Method::POST, "/v1/cameras", Some(add(USER, "wrong", None))).await;
        assert_eq!(e["error"]["code"], "camera_auth_failed", "{e}");
    }
    assert_eq!(fake.stats().refused, 1, "one wrong login reached XProtect");
    let (_, e) = h.call(Method::POST, "/v1/cameras", Some(add(USER, PASSWORD, None))).await;
    assert_eq!(e["error"]["code"], "choose_channel", "{e}");
    let channels: Vec<(String, bool)> = e["error"]["device"]["channels"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["name"].as_str().unwrap().to_string(), c["online"].as_bool().unwrap()))
        .collect();
    assert_eq!(
        channels,
        [("Back yard".into(), false), ("Driveway".into(), true), ("Front door".into(), true)]
    );
    let (status, c) = h
        .call(
            Method::POST,
            "/v1/cameras",
            Some(json!({ "brand": "xprotect", "host": fake.host(), "username": USER, "password": PASSWORD, "channel": 2 })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{c}");
    assert_eq!(
        (c["brand"].as_str(), c["name"].as_str(), c["model"].as_str()),
        (Some("xprotect"), Some("Front door"), Some("AXIS P3245-LVE"))
    );
    assert_eq!(c["capabilities"]["audio"], true);
    let id = c["id"].as_str().unwrap().to_string();
    let info = h.state.store.camera(&id).unwrap().unwrap().info_json;
    assert!(!info.contains(PASSWORD) && !info.contains("fake-token"), "{info}");
    h.camera_until(&id, "online", 30, |c| c["status"] == "online").await;
    // The warm sub stream plays over WebRTC.
    let sub = h.state.engine.source(&SourceKey::new(&id, StreamId::Sub)).unwrap();
    for _ in 0..200 {
        if sub.frames_total() >= 30 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(sub.frames_total() >= 30, "{} frames", sub.frames_total());
    assert!(sub.audio_config().is_some(), "its sound");
    // Events: a person, then motion.
    let front = fake.camera(0).id;
    fake.event(&front, PERSON_STARTED);
    h.kind_until(&id, "person", 15).await;
    fake.event(&front, PERSON_STOPPED);
    fake.event(&front, MOTION_STARTED);
    h.kind_until(&id, "motion", 15).await;
    fake.event(&front, MOTION_STOPPED);
    // A live picture from XProtect.
    let req = Request::builder()
        .uri(format!("/v1/cameras/{id}/snapshot?stream=main"))
        .header("authorization", format!("Bearer {}", h.owner))
        .body(Body::empty())
        .unwrap();
    assert_eq!(h.app.clone().oneshot(req).await.unwrap().status(), StatusCode::OK);
    // A Windows user's camera on the same server.
    let (status, c) = h
        .call(
            Method::POST,
            "/v1/cameras",
            Some(json!({ "brand": "xprotect", "host": fake.host(), "username": WINDOWS_USER, "password": WINDOWS_PASSWORD, "channel": 1 })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{c}");
    assert_eq!(c["name"], "Driveway");
    let s = fake.stats();
    assert!(s.windows_tokens >= 1 && s.windows_refused == 0 && s.refused == 1, "{s:?}");
    let _ = std::fs::remove_dir_all(&dir);
}
