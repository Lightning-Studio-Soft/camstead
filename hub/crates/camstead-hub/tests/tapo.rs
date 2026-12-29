//! Tapo through the hub's API (ADR 0059), against camstead-tapo's fake
//! camera and fake H200: the presets with the TP-Link password, a hub's
//! `choose_channel`, the password sealed beside the camera and never in its
//! details, pictures through the media engine's `tapo://` frame source, a
//! refused password costing one try, and the password given again.

#[path = "../../camstead-tapo/tests/fake/mod.rs"]
mod fake;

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
use camstead_tapo::{Ports, TapoFactory, Timing};
use fake::{Config, Fake, PASSWORD};
use serde_json::{Value, json};
use tower::ServiceExt;

struct Hub {
    state: AppState,
    app: Router,
    owner: String,
    dir: std::path::PathBuf,
}

impl Drop for Hub {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

async fn hub(fake: &Fake) -> Hub {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let dir = std::env::temp_dir().join(format!("camstead-tapo-test-{}", camstead_core::ids::new_id()));
    let notifier: Notifier = Arc::new(|_: &Camera, _: &Event| {});
    let doorbell = camstead_udp::bind_std("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let ports = Ports {
        api: fake.api.port(),
        stream: fake.stream.port(),
        doorbell,
        ..Ports::default()
    };
    let factories: Vec<Arc<dyn DriverFactory>> = vec![
        Arc::new(TapoFactory::with(ports, Timing::default())),
        Arc::new(camstead_rtsp::RtspFactory),
    ];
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
        dir,
    };
    let uri = api::next_pairing_code(&h.state).unwrap().uri;
    let code = uri.split("&c=").nth(1).unwrap().split('&').next().unwrap().to_string();
    let (status, body) = h
        .call(
            Method::POST,
            "/v1/pair",
            "",
            Some(json!({ "code": code, "deviceName": "Owner", "platform": "android" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    h.owner = body["token"].as_str().unwrap().to_string();
    h
}

impl Hub {
    async fn call(&self, method: Method, path: &str, token: &str, body: Option<Value>) -> (StatusCode, Value) {
        let mut req = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {token}"));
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

    async fn add(&self, body: Value) -> (StatusCode, Value) {
        let owner = self.owner.clone();
        self.call(Method::POST, "/v1/cameras", &owner, Some(body)).await
    }

    /// Pictures arrive at the camera's main stream (through `tapo://`).
    async fn frames(&self, id: &str) -> usize {
        let source = self
            .state
            .engine
            .source(&SourceKey::new(id, StreamId::Main))
            .expect("a main stream");
        assert!(source.has_frame_source(), "{}", source.url());
        let (_, mut rx) = source.subscribe();
        source.acquire();
        source.start();
        let mut n = 0;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
        while n < 5 && tokio::time::Instant::now() < deadline {
            if let Ok(Ok(_)) = tokio::time::timeout(Duration::from_secs(2), rx.recv()).await {
                n += 1;
            }
        }
        source.release();
        source.stop();
        n
    }
}

#[tokio::test]
async fn a_wired_tapo_with_the_tp_link_password_streams_through_its_own_protocol() {
    let fake = Fake::start(Config::camera()).await;
    let h = hub(&fake).await;
    // The tapo preset: no Camera Account, the TP-Link password.
    let (status, cam) = h
        .add(json!({ "preset": "tapo", "host": "127.0.0.1", "username": "admin", "password": "", "cloudPassword": PASSWORD }))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{cam}");
    assert_eq!(cam["brand"], "tapo");
    assert!(cam["capabilities"]["ptz"]["presets"].as_bool().unwrap());
    let id = cam["id"].as_str().unwrap().to_string();
    // Kept sealed beside the camera, never in its details.
    let rec = h.state.store.camera(&id).unwrap().unwrap();
    assert_eq!(rec.cloud_password.as_deref(), Some(PASSWORD));
    assert!(!rec.info_json.contains(PASSWORD), "{}", rec.info_json);
    assert!(h.frames(&id).await >= 5, "pictures through tapo://");
    // The presets through the API.
    let owner = h.owner.clone();
    let (status, presets) = h.call(Method::GET, &format!("/v1/cameras/{id}/ptz/presets"), &owner, None).await;
    assert_eq!(status, StatusCode::OK, "{presets}");
    assert_eq!(presets["presets"][0]["name"], "Door");
    // Given again (the owner changed it at TP-Link): kept, and the camera
    // starts again with it.
    fake.set_password("a-new-tp-link-pw");
    let (status, body) = h
        .call(
            Method::PUT,
            &format!("/v1/cameras/{id}/password"),
            &owner,
            Some(json!({ "password": "", "cloudPassword": "a-new-tp-link-pw" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let rec = h.state.store.camera(&id).unwrap().unwrap();
    assert_eq!(rec.cloud_password.as_deref(), Some("a-new-tp-link-pw"));
    assert!(h.frames(&id).await >= 5, "with the new one");
}

#[tokio::test]
async fn a_tapo_hub_lists_its_cameras_and_a_wrong_password_is_one_try() {
    let fake = Fake::start(Config::hub()).await;
    let h = hub(&fake).await;
    // The address as the owner types it; the fake's API port is the factory's.
    let host = "127.0.0.1";
    let (status, body) = h
        .add(json!({ "preset": "tapo-battery", "host": host, "username": "admin", "password": "", "cloudPassword": "not-it" }))
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "camera_auth_failed");
    let requests = fake.state().login_requests;
    let (status, _) = h
        .add(json!({ "preset": "tapo-battery", "host": host, "username": "admin", "password": "", "cloudPassword": "not-it" }))
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(fake.state().login_requests, requests, "held: nothing sent the second time");
    assert_eq!(fake.state().password_tries, 0, "the camera's proof showed it wrong first");

    let (status, body) = h
        .add(json!({ "preset": "tapo-battery", "host": host, "username": "admin", "password": "", "cloudPassword": PASSWORD }))
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "choose_channel");
    let channels = body["error"]["device"]["channels"].as_array().unwrap();
    assert_eq!(channels.len(), 2, "{body}");
    assert_eq!(channels[0]["name"], "Garden 1");
    let (status, cam) = h
        .add(json!({ "brand": "tapo", "host": host, "username": "admin", "password": "", "channel": 0, "cloudPassword": PASSWORD }))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{cam}");
    assert!(cam["capabilities"]["battery"].as_bool().unwrap());
    let id = cam["id"].as_str().unwrap().to_string();
    // A battery camera keeps no warm stream: nothing plays until watched.
    let source = h.state.engine.source(&SourceKey::new(&id, StreamId::Sub)).unwrap();
    assert!(!source.is_running());
    assert!(h.frames(&id).await >= 5, "through the hub, for that camera");
    // The same hub's other camera is the next channel.
    let (status, again) = h
        .add(json!({ "brand": "tapo", "host": host, "username": "admin", "password": "", "channel": 0, "cloudPassword": PASSWORD }))
        .await;
    assert_eq!(
        (status, again["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("already_added"))
    );
}
