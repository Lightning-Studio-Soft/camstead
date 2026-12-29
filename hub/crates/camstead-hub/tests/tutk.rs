//! A Wyze camera at home through the hub's API (ADR 0082), against the fake
//! Wyze cloud and a fake TUTK camera on loopback: `capabilities.localVideo`
//! and talk when added, live view with no yes (its streams registered at
//! once, nothing asked of Wyze's live view), the cloud's switch changing
//! only the fallback (off keeps the streams, on keeps video at home while
//! the camera answers), then the camera gone: the cloud's live view only
//! once on.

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
use camstead_tutk::codec;
use camstead_wyze::fake::camera::{FakeCamera, HOMES};
use camstead_wyze::fake::{self, FakeTutk, FakeWyze, Mfa, Options as FakeOptions};
use serde_json::{Value, json};
use tower::ServiceExt;

struct Hub {
    state: AppState,
    app: Router,
    owner: String,
}

async fn hub(dir: &std::path::Path, fake: &FakeWyze, tutk_port: u16) -> Hub {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let notifier: Notifier = Arc::new(|_: &Camera, _: &Event| {});
    let mut opts = fake.driver_options();
    opts.timing.linger = Duration::from_millis(300);
    opts.timing.retry_after = Duration::from_millis(300);
    opts.list_fresh = Duration::from_millis(200);
    opts.tutk_port = tutk_port;
    let factories: Vec<Arc<dyn DriverFactory>> = vec![Arc::new(camstead_wyze::WyzeFactory::new(opts))];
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
        let resp = tokio::time::timeout(Duration::from_secs(40), self.app.clone().oneshot(req))
            .await
            .expect("an answer in 40 s")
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
}

async fn until(what: &str, secs: u64, mut ok: impl FnMut() -> bool) {
    for _ in 0..secs * 20 {
        if ok() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out: {what}");
}

/// A WebRTC offer with video and sound, as a phone's.
fn offer() -> String {
    use str0m::media::{Direction, MediaKind};
    let mut rtc = str0m::RtcConfig::new().build(std::time::Instant::now());
    let mut change = rtc.sdp_api();
    change.add_media(MediaKind::Video, Direction::RecvOnly, None, None, None);
    change.add_media(MediaKind::Audio, Direction::RecvOnly, None, None, None);
    change.apply().unwrap().0.to_sdp_string()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wyze_camera_at_home_through_the_hub() {
    let home = &HOMES[0];
    let cam = FakeCamera::start(
        "127.0.0.1:0".parse().unwrap(),
        home.uid,
        home.enr,
        home.mac,
        false,
        true,
        (codec::PCMA, 8000),
        3,
    )
    .await
    .unwrap();
    let mut o = FakeOptions {
        mfa: Mfa::None,
        ..FakeOptions::default()
    };
    for d in &mut o.devices {
        if d.mac == home.mac {
            d.tutk = Some(FakeTutk {
                uid: home.uid.into(),
                enr: home.enr.into(),
                ip: "127.0.0.1".into(),
                dtls: true,
            });
        }
    }
    let cloud = FakeWyze::start(o).await;
    let dir = std::env::temp_dir().join(format!("camstead-tutk-test-{}", camstead_core::ids::new_id()));
    let h = hub(&dir, &cloud, cam.camera.addr().port()).await;
    let add = |channel: Option<u8>| {
        json!({ "preset": "wyze-cloud", "host": "", "username": fake::EMAIL, "password": fake::PASSWORD, "channel": channel,
                "makerKey": { "keyId": fake::KEY_ID, "apiKey": fake::API_KEY } })
    };
    let (status, e) = h.call(Method::POST, "/v1/cameras", Some(add(None))).await;
    assert_eq!(e["error"]["code"], "choose_channel", "{status} {e}");
    let porch = e["error"]["device"]["channels"]
        .as_array()
        .unwrap()
        .iter()
        .position(|c| c["name"] == "Front Porch")
        .unwrap();
    let (status, c) = h.call(Method::POST, "/v1/cameras", Some(add(Some(porch as u8 + 1)))).await;
    assert_eq!(status, StatusCode::CREATED, "{c}");
    let id = c["id"].as_str().unwrap().to_string();
    let caps = &c["capabilities"];
    assert_eq!(
        (caps["localVideo"].as_bool(), caps["talk"].as_bool(), caps["cloudVideo"].as_str()),
        (Some(true), Some(true), Some("wyze")),
        "{c}"
    );
    assert_eq!(c["cloudVideo"], "ask", "the cloud's way stays off until asked");
    // Its streams are registered at once: live view with no yes.
    assert!(h.state.engine.source(&SourceKey::new(&id, StreamId::Sub)).is_some());
    let live = json!({ "stream": "sub", "sdp": offer() });
    let (status, answer) = h.call(Method::POST, &format!("/v1/cameras/{id}/live"), Some(live.clone())).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let source = h.state.engine.source(&SourceKey::new(&id, StreamId::Sub)).unwrap();
    until("frames from home", 25, || source.frames_total() >= 15).await;
    assert_eq!(cloud.stats().kvs_viewers, 0, "nothing asked of Wyze's live view");
    assert!(cloud.stats().streams.is_empty());
    // One stream at a time and on demand: once the viewer leaves, the
    // stream stops and the camera's TUTK session ends (2026-10-23: the
    // engine left such a camera's Standard stream on after its viewer).
    assert!(h.state.engine.is_single_stream(&id));
    let session = answer["sessionId"].as_str().unwrap().to_string();
    let (status, _) = h.call(Method::DELETE, &format!("/v1/live/{session}"), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    until("the stream stopped", 15, || !source.is_running()).await;
    until("the camera's session ended", 10, || {
        camstead_tutk::fake::Stats::get(&cam.camera.stats.open) == 0
    })
    .await;
    let frames = || camstead_tutk::fake::Stats::get(&cam.camera.stats.frames);
    let sent = frames();
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(frames(), sent, "the camera still sends");
    let (status, answer) = h.call(Method::POST, &format!("/v1/cameras/{id}/live"), Some(live.clone())).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let before = source.frames_total();
    until("watched again", 25, || source.frames_total() >= before + 15).await;
    // The switch is only the fallback: off keeps the streams, on keeps home.
    let path = format!("/v1/cameras/{id}/cloud-video");
    let (status, c) = h.call(Method::PUT, &path, Some(json!({ "on": false }))).await;
    assert_eq!((status, c["cloudVideo"].as_str()), (StatusCode::OK, Some("off")));
    assert!(
        h.state.engine.source(&SourceKey::new(&id, StreamId::Sub)).is_some(),
        "still registered"
    );
    let before = source.frames_total();
    until("still playing", 10, || source.frames_total() >= before + 10).await;
    let (status, _) = h.call(Method::PUT, &path, Some(json!({ "on": true }))).await;
    assert_eq!(status, StatusCode::OK);
    let before = source.frames_total();
    until("at home with the yes", 10, || source.frames_total() >= before + 10).await;
    assert_eq!(cloud.stats().kvs_viewers, 0, "home first, even with the yes");
    // The camera gone from home: Wyze's live view, as the owner allowed.
    cam.camera.power.set_off(true);
    cam.camera.drop_sessions();
    until("frames through Wyze's cloud", 60, || cloud.stats().kvs_viewers >= 1).await;
    let before = source.frames_total();
    until("playing again", 30, || source.frames_total() >= before + 10).await;
    let _ = std::fs::remove_dir_all(&dir);
}
