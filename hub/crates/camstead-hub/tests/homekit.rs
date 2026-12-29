//! HomeKit cameras through the hub's API (ADR 0062), against the fake HAP
//! camera: discovery with the accessory's id and its paired flag, the
//! catalog's entry, a wrong setup code (one try, then held), the pairing
//! kept as the camera's password (never the code), online from its events,
//! a picture, live view through the camera's frame source, motion as an
//! event, a restart from the kept pairing, an accessory in Apple Home
//! refused, and removal unpairing it.

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use camstead_core::api::*;
use camstead_core::clock::SystemClock;
use camstead_core::driver::DriverFactory;
use camstead_homekit::Pairing;
use camstead_homekit::fake::{FakeHap, FakeOptions};
use camstead_hub::cameras::Notifier;
use camstead_hub::net::Interfaces;
use camstead_hub::state::AppState;
use camstead_hub::{HubOptions, api};
use camstead_media::SourceKey;
use serde_json::{Value, json};
use tower::ServiceExt;

struct Hub {
    state: AppState,
    app: Router,
    owner: String,
}

async fn hub(dir: &std::path::Path, fake: &FakeHap) -> Hub {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let notifier: Notifier = Arc::new(|_: &Camera, _: &Event| {});
    let factories: Vec<Arc<dyn DriverFactory>> = vec![
        Arc::new(camstead_homekit::HomekitFactory::new(camstead_homekit::Options::unicast(vec![
            fake.mdns_addr().unwrap(),
        ]))),
        Arc::new(camstead_rtsp::RtspFactory),
    ];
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
        let v: Value = serde_json::from_slice(&bytes).unwrap();
        v["token"].as_str().unwrap().to_string()
    }

    async fn camera_until(&self, id: &str, what: &str, secs: u64, ok: impl Fn(&Value) -> bool) -> Value {
        for _ in 0..secs * 10 {
            let c = self.call(Method::GET, &format!("/v1/cameras/{id}"), None).await.1;
            if ok(&c) {
                return c;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("{what}: {}", self.call(Method::GET, &format!("/v1/cameras/{id}"), None).await.1);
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

fn temp_dir() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("camstead-homekit-test-{}", camstead_core::ids::new_id()))
}

/// A WebRTC offer with H.264 video, as a phone's.
fn offer() -> String {
    use str0m::media::{Direction, MediaKind};
    let mut rtc = str0m::RtcConfig::new().build(std::time::Instant::now());
    let mut change = rtc.sdp_api();
    change.add_media(MediaKind::Video, Direction::RecvOnly, None, None, None);
    change.add_media(MediaKind::Audio, Direction::RecvOnly, None, None, None);
    change.apply().unwrap().0.to_sdp_string()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_homekit_camera_through_the_hub() {
    let fake = FakeHap::start(FakeOptions::default()).await;
    let id_hap = fake.options().id;
    let dir = temp_dir();
    let h = hub(&dir, &fake).await;

    // The catalog's HomeKit entry asks for the setup code.
    let (_, catalog) = h.call(Method::GET, "/v1/catalog", None).await;
    let hk = catalog["brands"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["name"] == "HomeKit")
        .expect("HomeKit listed");
    assert_eq!(hk["presets"][0]["setupCode"], true, "{hk}");
    assert_eq!(hk["presets"][0]["driver"], "homekit");

    // Discovery: the accessory, its id, not paired.
    let (_, found) = h.call(Method::GET, "/v1/discovery", None).await;
    let d = found["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["brand"] == "homekit")
        .unwrap_or_else(|| panic!("found: {found}"))
        .clone();
    assert_eq!(d["deviceId"], json!(id_hap));
    assert_eq!(d["paired"], json!(false));
    assert_eq!(d["host"], "127.0.0.1");
    assert_eq!(d["name"], "Fake Cam");

    // A wrong code: refused once, then held (the camera saw one try).
    let add = |code: &str| json!({ "brand": "homekit", "host": "127.0.0.1", "username": id_hap, "password": code, "name": "Porch" });
    for _ in 0..2 {
        let (status, e) = h.call(Method::POST, "/v1/cameras", Some(add("222-33-444"))).await;
        assert_eq!(
            (status, e["error"]["code"].as_str()),
            (StatusCode::CONFLICT, Some("camera_auth_failed")),
            "{e}"
        );
    }
    assert_eq!(fake.stats().wrong_codes, 1);

    // The right code: added, the pairing kept, never the code.
    let (status, cam) = h.call(Method::POST, "/v1/cameras", Some(add("03145154"))).await;
    assert_eq!(status, StatusCode::CREATED, "{cam}");
    let id = cam["id"].as_str().unwrap().to_string();
    assert_eq!(cam["brand"], "homekit");
    assert_eq!(cam["capabilities"]["detections"], json!(["motion"]));
    assert_eq!(cam["capabilities"]["talk"], true, "a speaker, Opus agreed");
    let stored = h.state.store.camera(&id).unwrap().unwrap();
    let pairing = Pairing::decode(&stored.password).expect("the pairing is the stored password");
    assert_eq!(pairing.accessory, id_hap);
    assert!(fake.knows(&pairing.controller_id()));
    assert!(!stored.info_json.contains("hk1."), "the pairing isn't kept in extra");
    h.camera_until(&id, "online", 20, |c| c["status"] == "online").await;

    // A picture.
    let req = Request::builder()
        .uri(format!("/v1/cameras/{id}/snapshot"))
        .header("authorization", format!("Bearer {}", h.owner))
        .body(Body::empty())
        .unwrap();
    let resp = h.app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let jpeg = axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap();
    assert!(jpeg.starts_with(&[0xff, 0xd8]));

    // Live view: the sub stream through the camera's frame source.
    let (status, answer) = h
        .call(
            Method::POST,
            &format!("/v1/cameras/{id}/live"),
            Some(json!({ "stream": "sub", "sdp": offer() })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let source = h.state.engine.source(&SourceKey::new(&id, StreamId::Sub)).expect("registered");
    until("frames from the camera", 25, || source.frames_total() >= 15).await;
    assert!(fake.stats().streams_now >= 1);
    // Talk on it: the speaker takes the hub's talk path (8 kHz). This test's
    // viewer never connects its WebRTC, so there's no microphone to hear
    // (`talk_not_ready`); the QA script talks through a real one.
    let session = answer["sessionId"].as_str().unwrap();
    let (status, e) = h.call(Method::POST, &format!("/v1/live/{session}/talk"), None).await;
    assert_eq!(
        (status, e["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("talk_not_ready")),
        "{e}"
    );

    // Motion is an event.
    fake.motion(1, true);
    let mut found = false;
    for _ in 0..100 {
        let (_, events) = h.call(Method::GET, &format!("/v1/events?cameraId={id}"), None).await;
        if events["events"].as_array().unwrap().iter().any(|e| e["kind"] == "motion") {
            found = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(found, "motion as an event");
    fake.motion(1, false);

    // An accessory in Apple Home (here: paired with this hub already) can't
    // be added with its code by anyone else.
    let other = FakeHap::start(FakeOptions {
        id: "0E:12:A7:C3:55:F9".into(),
        mdns: None,
        ..FakeOptions::default()
    })
    .await;
    let mut taken = add("031-45-154");
    taken["host"] = json!(other.addr().to_string());
    taken["username"] = json!("0E:12:A7:C3:55:F9");
    let first = h.call(Method::POST, "/v1/cameras", Some(taken.clone())).await;
    assert_eq!(first.0, StatusCode::CREATED, "{}", first.1);
    let second_hub_dir = temp_dir();
    // A second hub (its searches go to the first camera only): the
    // accessory itself refuses another pair-setup.
    let h2 = hub(&second_hub_dir, &fake).await;
    let (status, e) = h2.call(Method::POST, "/v1/cameras", Some(taken)).await;
    assert_eq!(
        (status, e["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("already_paired")),
        "{e}"
    );

    // Reset: the camera forgets the hub (its pairing is refused); the
    // owner gives its code again and the hub pairs anew.
    fake.reset();
    h.camera_until(&id, "auth_failed after a reset", 30, |c| c["status"] == "auth_failed")
        .await;
    let (status, c) = h
        .call(
            Method::PUT,
            &format!("/v1/cameras/{id}/password"),
            Some(json!({ "password": "031-45-154" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{c}");
    let again = Pairing::decode(&h.state.store.camera(&id).unwrap().unwrap().password).expect("a new pairing kept");
    assert_ne!(again.controller, pairing.controller);
    assert!(fake.knows(&again.controller_id()));
    h.camera_until(&id, "online again", 30, |c| c["status"] == "online").await;
    let pairing = again;

    // Removed: the hub's pairing goes from the camera.
    let (status, _) = h.call(Method::DELETE, &format!("/v1/cameras/{id}"), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(!fake.knows(&pairing.controller_id()));
    assert_eq!(fake.stats().removals, 1);
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&second_hub_dir);
}
