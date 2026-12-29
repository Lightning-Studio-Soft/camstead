//! Cameras whose keys come from the maker's cloud, through the hub's API
//! (ADR 0060), with the Xiaomi driver against its fake cloud and camera:
//! the catalog names the maker; a preset add without the opt-in is
//! refused before anything is sent; the code check's two steps; Xiaomi's
//! servers down; with the opt-in the camera is added, goes online from its
//! video (the hub's own engine opening the camera's frame source, ADR
//! 0059), keeps the opt-in, and
//! no API answer carries the account's password.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use camstead_cloudkeys::VideoCodec;
use camstead_core::api::*;
use camstead_core::clock::SystemClock;
use camstead_core::driver::DriverFactory;
use camstead_hub::cameras::Notifier;
use camstead_hub::net::Interfaces;
use camstead_hub::state::AppState;
use camstead_hub::{HubOptions, api};
use camstead_xiaomi::fake::{CameraConfig, FakeAccount, FakeCamera, FakeCloud, Outage, Sound, device};
use camstead_xiaomi::{Endpoints, XiaomiFactory};
use serde_json::{Value, json};
use tower::ServiceExt;

const USER: &str = "qa-xiaomi@example.com";
const PASSWORD: &str = "fake-mi-password-1";
const CODE_USER: &str = "qa-code@example.com";

struct Hub {
    state: AppState,
    app: Router,
    owner: String,
    _dir: TempDir,
}

struct TempDir(std::path::PathBuf);
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct World {
    hub: Hub,
    cloud: FakeCloud,
    _camera: FakeCamera,
}

async fn world() -> World {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let localhost: SocketAddr = "127.0.0.1:0".parse().unwrap();
    let dev = device("100000001", "chuangmi.camera.fake01", "127.0.0.1", "us");
    let private = dev.private;
    let cloud = FakeCloud::start(
        localhost,
        vec![
            FakeAccount {
                user: USER.into(),
                password: PASSWORD.into(),
                code: None,
            },
            FakeAccount {
                user: CODE_USER.into(),
                password: PASSWORD.into(),
                code: Some("482913".into()),
            },
        ],
        vec![dev],
    )
    .await
    .unwrap();
    let camera = FakeCamera::start(
        localhost,
        CameraConfig {
            codec: VideoCodec::H265,
            sound: Sound::Opus,
            tcp: false,
            private,
            sign_secret: cloud.state.sign_secret.clone(),
        },
    )
    .await
    .unwrap();
    let mut ep = Endpoints::at(&cloud.url, camera.addr.port());
    ep.timeout = Duration::from_secs(2);
    // eufy's driver too, unused but for the catalog: a preset is listed only
    // where the hub has its driver.
    let factories: Vec<Arc<dyn DriverFactory>> = vec![
        Arc::new(XiaomiFactory::with_endpoints(ep)),
        Arc::new(camstead_eufy::EufyFactory::new()),
        Arc::new(camstead_rtsp::RtspFactory),
    ];
    let dir = std::env::temp_dir().join(format!("camstead-maker-cloud-test-{}", camstead_core::ids::new_id()));
    let notifier: Notifier = Arc::new(|_: &Camera, _: &Event| {});
    let state = camstead_hub::start(HubOptions {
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
    })
    .await
    .unwrap();
    let app = api::router(state.clone());
    let mut hub = Hub {
        state,
        app,
        owner: String::new(),
        _dir: TempDir(dir),
    };
    hub.owner = hub.pair("Owner").await;
    World {
        hub,
        cloud,
        _camera: camera,
    }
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
        let resp = self.app.clone().oneshot(req).await.unwrap();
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
        let v: Value = serde_json::from_slice(&bytes).unwrap();
        v["token"].as_str().unwrap().to_string()
    }
}

fn add(user: &str, extra: Value) -> Value {
    let mut body = json!({"preset": "xiaomi", "host": "127.0.0.1", "username": user, "password": PASSWORD});
    for (k, v) in extra.as_object().unwrap() {
        body[k] = v.clone();
    }
    body
}

#[tokio::test]
async fn the_catalog_names_the_maker() {
    let w = world().await;
    let (status, body) = w.hub.call(Method::GET, "/v1/catalog", None).await;
    assert_eq!(status, StatusCode::OK);
    let brands = body["brands"].as_array().unwrap();
    let xiaomi = brands.iter().find(|b| b["name"] == "Xiaomi").unwrap();
    let preset = xiaomi["presets"].as_array().unwrap().iter().find(|p| p["id"] == "xiaomi").unwrap();
    assert_eq!(preset["makerCloud"], "Xiaomi");
    assert_eq!(preset["driver"], "xiaomi");
    let eufy = brands.iter().find(|b| b["name"] == "eufy").unwrap();
    let p2p = eufy["presets"].as_array().unwrap().iter().find(|p| p["id"] == "eufy-p2p").unwrap();
    assert_eq!(p2p["makerCloud"], "eufy");
    // The other presets don't name one.
    let others = brands
        .iter()
        .flat_map(|b| b["presets"].as_array().unwrap())
        .filter(|p| p.get("makerCloud").is_some())
        .count();
    assert_eq!(others, 2);
}

#[tokio::test]
async fn without_the_opt_in_nothing_is_sent() {
    let w = world().await;
    for extra in [json!({}), json!({"makerCloud": false})] {
        let (status, body) = w.hub.call(Method::POST, "/v1/cameras", Some(add(USER, extra))).await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["error"]["code"], "maker_cloud_off");
    }
    assert_eq!(w.cloud.requests(), 0, "not one request to Xiaomi");
    let (_, list) = w.hub.call(Method::GET, "/v1/cameras", None).await;
    assert_eq!(list["cameras"].as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn a_code_check_then_the_code() {
    let w = world().await;
    let (status, body) = w
        .hub
        .call(Method::POST, "/v1/cameras", Some(add(CODE_USER, json!({"makerCloud": true}))))
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "maker_code_needed");
    assert!(body["error"]["message"].as_str().unwrap().contains("q***@example.com"), "{body}");
    assert_eq!(body["error"]["details"]["sentTo"], "q***@example.com");
    let (status, body) = w
        .hub
        .call(
            Method::POST,
            "/v1/cameras",
            Some(add(CODE_USER, json!({"makerCloud": true, "makerCode": "482913"}))),
        )
        .await;
    assert!(status.is_success(), "{status}: {body}");
    assert_eq!(body["brand"], "xiaomi");
}

#[tokio::test]
async fn xiaomis_servers_down_is_a_short_error() {
    let w = world().await;
    w.cloud.set_outage(Outage::Error);
    let started = std::time::Instant::now();
    let (status, body) = w
        .hub
        .call(Method::POST, "/v1/cameras", Some(add(USER, json!({"makerCloud": true}))))
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "maker_cloud_down");
    assert!(started.elapsed() < Duration::from_secs(10));
    // A refused password: the hub's usual answer.
    w.cloud.set_outage(Outage::Off);
    let mut wrong = add(USER, json!({"makerCloud": true}));
    wrong["password"] = json!("not-the-password");
    let (status, body) = w.hub.call(Method::POST, "/v1/cameras", Some(wrong)).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "camera_auth_failed");
}

#[tokio::test]
async fn with_the_opt_in_the_camera_is_added_and_goes_online() {
    let w = world().await;
    let (status, cam) = w
        .hub
        .call(Method::POST, "/v1/cameras", Some(add(USER, json!({"makerCloud": true}))))
        .await;
    assert!(status.is_success(), "{status}: {cam}");
    assert_eq!(cam["brand"], "xiaomi");
    assert_eq!(cam["model"], "chuangmi.camera.fake01");
    assert_eq!(cam["streams"][0]["codec"], "h265");
    let id = cam["id"].as_str().unwrap().to_string();
    let text = cam.to_string();
    assert!(!text.contains(PASSWORD), "no password in the answer");
    // Online from its video: the hub's engine opens the camera's frame
    // source, which fetches a key and reaches the fake camera.
    let mut status = String::new();
    for _ in 0..60 {
        let (_, c) = w.hub.call(Method::GET, &format!("/v1/cameras/{id}"), None).await;
        status = c["status"].as_str().unwrap_or_default().to_string();
        if status == "online" {
            assert_eq!(c["capabilities"]["audio"], true);
            break;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    assert_eq!(status, "online");
    // The opt-in is kept with the camera; the password stays out of the info.
    let stored = w.hub.state.store.cameras().unwrap();
    let info: Value = serde_json::from_str(&stored[0].info_json).unwrap();
    assert_eq!(info["extra"]["makerCloud"], true);
    assert!(!stored[0].info_json.contains(PASSWORD));
    // Adding it again is "already added", without a second login.
    let logins = w.cloud.password_logins();
    let (status, body) = w
        .hub
        .call(Method::POST, "/v1/cameras", Some(add(USER, json!({"makerCloud": true}))))
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "already_added");
    assert_eq!(w.cloud.password_logins(), logins);
    // The account's password given again (`PUT …/password`): checked with
    // the stored opt-in, kept, and the camera started again.
    let (status, body) = w
        .hub
        .call(
            Method::PUT,
            &format!("/v1/cameras/{id}/password"),
            Some(json!({"password": PASSWORD})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = w
        .hub
        .call(
            Method::PUT,
            &format!("/v1/cameras/{id}/password"),
            Some(json!({"password": "not-it"})),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "camera_auth_failed");
}
