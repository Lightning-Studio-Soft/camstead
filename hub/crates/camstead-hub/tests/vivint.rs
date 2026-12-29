//! Vivint through the hub's API (ADR 0072), against the fake Vivint cloud
//! and its RTSP servers on loopback: the catalog's entry with Vivint's
//! opt-in; nothing sent before it; the sign-in's code; the account's
//! cameras as channels; the kept login (the refresh token only, sealed);
//! the camera online from its LAN video with sound (no cloud video, no
//! first-view question); a person and a doorbell's press as events; the
//! RTSP logins turned over and read again; the sign-in revoked and given
//! again with its code; never the alarm.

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
use camstead_vivint::Login;
use camstead_vivint::fake::{CODE, EMAIL, FakeVivint, Options as FakeOptions, PASSWORD};
use serde_json::{Value, json};
use tower::ServiceExt;

struct Hub {
    state: AppState,
    app: Router,
    owner: String,
}

async fn hub(dir: &std::path::Path, fake: &FakeVivint) -> Hub {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let notifier: Notifier = Arc::new(|_: &Camera, _: &Event| {});
    let mut opts = fake.driver_options();
    opts.recheck = Duration::from_secs(2);
    opts.cameras_fresh = Duration::from_millis(300);
    let factories: Vec<Arc<dyn DriverFactory>> = vec![
        Arc::new(camstead_vivint::VivintFactory::new(opts)),
        Arc::new(camstead_rtsp::RtspFactory),
    ];
    let state = camstead_hub::start(HubOptions {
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
    })
    .await
    .unwrap();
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

    async fn camera(&self, id: &str) -> Value {
        self.call(Method::GET, &format!("/v1/cameras/{id}"), &self.owner, None).await.1
    }

    async fn camera_until(&self, id: &str, what: &str, secs: u64, ok: impl Fn(&Value) -> bool) -> Value {
        for _ in 0..secs * 10 {
            let c = self.camera(id).await;
            if ok(&c) {
                return c;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("{what}: {}", self.camera(id).await);
    }

    async fn event_until(&self, id: &str, kind: &str, secs: u64) {
        for _ in 0..secs * 10 {
            let (_, events) = self
                .call(Method::GET, &format!("/v1/events?cameraId={id}"), &self.owner, None)
                .await;
            if events["events"].as_array().unwrap().iter().any(|e| e["kind"] == kind) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("no {kind} event");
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
    std::env::temp_dir().join(format!("camstead-vivint-test-{}", camstead_core::ids::new_id()))
}

/// A WebRTC offer with H.264 video and sound, as a phone's.
fn offer() -> String {
    use str0m::media::{Direction, MediaKind};
    let mut rtc = str0m::RtcConfig::new().build(std::time::Instant::now());
    let mut change = rtc.sdp_api();
    change.add_media(MediaKind::Video, Direction::RecvOnly, None, None, None);
    change.add_media(MediaKind::Audio, Direction::RecvOnly, None, None, None);
    change.apply().unwrap().0.to_sdp_string()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_vivint_camera_through_the_hub() {
    let fake = FakeVivint::start(FakeOptions {
        hold: Duration::from_secs(3),
        ..FakeOptions::default()
    })
    .await;
    let dir = temp_dir();
    let h = hub(&dir, &fake).await;

    // The catalog's entry: a sign-in with Vivint's opt-in.
    let (_, catalog) = h.call(Method::GET, "/v1/catalog", &h.owner, None).await;
    let vivint = catalog["brands"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["name"] == "Vivint")
        .expect("Vivint listed");
    let preset = &vivint["presets"][0];
    assert_eq!(
        (preset["id"].as_str(), preset["signIn"].as_bool(), preset["makerCloud"].as_str()),
        (Some("vivint"), Some(true), Some("Vivint"))
    );

    // Without the opt-in nothing is sent.
    let add = |extra: Value| {
        let mut v = json!({ "preset": "vivint", "host": "", "username": EMAIL, "password": PASSWORD });
        for (k, x) in extra.as_object().unwrap() {
            v[k] = x.clone();
        }
        v
    };
    let (status, e) = h.call(Method::POST, "/v1/cameras", &h.owner, Some(add(json!({})))).await;
    assert_eq!(
        (status, e["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("maker_cloud_off")),
        "{e}"
    );
    assert_eq!(fake.stats().sign_ins, 0, "nothing sent before the opt-in");
    // The code, then the account's cameras.
    let (status, e) = h
        .call(Method::POST, "/v1/cameras", &h.owner, Some(add(json!({ "makerCloud": true }))))
        .await;
    assert_eq!(
        (status, e["error"]["code"].as_str(), e["error"]["details"]["sentTo"].as_str()),
        (StatusCode::CONFLICT, Some("maker_code_needed"), Some("your phone or email")),
        "{e}"
    );
    let (status, e) = h
        .call(
            Method::POST,
            "/v1/cameras",
            &h.owner,
            Some(add(json!({ "makerCloud": true, "makerCode": "111111" }))),
        )
        .await;
    assert_eq!(
        (status, e["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("maker_code_wrong")),
        "{e}"
    );
    let (status, e) = h
        .call(
            Method::POST,
            "/v1/cameras",
            &h.owner,
            Some(add(json!({ "makerCloud": true, "makerCode": CODE }))),
        )
        .await;
    assert_eq!(
        (status, e["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("choose_channel")),
        "{e}"
    );
    let device = &e["error"]["device"];
    assert_eq!(
        (device["kind"].as_str(), device["name"].as_str()),
        (Some("account"), Some("Vivint"))
    );
    assert_eq!(
        device["channels"].as_array().unwrap().len(),
        3,
        "the lock and the panel aren't cameras"
    );

    // The front door, as the app adds a chosen channel (from 1 with a preset).
    let (status, cam) = h
        .call(
            Method::POST,
            "/v1/cameras",
            &h.owner,
            Some(add(json!({ "makerCloud": true, "channel": 1 }))),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{cam}");
    let id = cam["id"].as_str().unwrap().to_string();
    assert_eq!((cam["brand"].as_str(), cam["name"].as_str()), (Some("vivint"), Some("Front Door")));
    assert_eq!(cam["host"], camstead_vivint::account_host(EMAIL));
    // Its video is local: no question, no cloud video.
    assert!(
        cam.get("cloudVideo").is_none() && cam["capabilities"].get("cloudVideo").is_none(),
        "{cam}"
    );
    assert!(cam["capabilities"]["detections"].as_array().unwrap().contains(&json!("visitor")));
    // Kept: the refresh token alone; the RTSP logins nowhere.
    let record = h.state.store.camera(&id).unwrap().unwrap();
    assert!(Login::decode_kept(&record.password).is_some(), "the kept login");
    assert_ne!(record.password, PASSWORD);
    assert!(record.info_json.contains("\"makerCloud\":true"), "{}", record.info_json);
    for secret in fake.rtsp_passwords().iter().map(String::as_str).chain([PASSWORD, fake.mbc()]) {
        assert!(!record.info_json.contains(secret) && !record.password.contains(secret), "{secret}");
    }
    assert!(!record.info_json.contains("keepAsPassword"));

    // Online from its LAN video, with Opus as G.711.
    h.camera_until(&id, "online from its video", 20, |c| c["status"] == "online").await;
    let sub = h
        .state
        .engine
        .source(&SourceKey::new(&id, StreamId::Sub))
        .expect("the sub stream, warm as a LAN camera's");
    until("frames from the camera's own stream", 20, || sub.frames_total() >= 15).await;
    until("its sound", 10, || sub.audio_config().is_some()).await;
    assert_eq!(fake.stats().camera.plays, 1, "{:?}", fake.stats().camera);
    let live = json!({ "stream": "main", "sdp": offer() });
    let (status, answer) = h.call(Method::POST, &format!("/v1/cameras/{id}/live"), &h.owner, Some(live)).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let main = h.state.engine.source(&SourceKey::new(&id, StreamId::Main)).unwrap();
    until("the HD stream", 20, || main.frames_total() >= 10).await;
    let session = answer["sessionId"].as_str().unwrap().to_string();
    assert_eq!(
        h.call(Method::DELETE, &format!("/v1/live/{session}"), &h.owner, None).await.0,
        StatusCode::NO_CONTENT
    );

    // A person and a press from PubNub.
    until("PubNub subscribed", 15, || fake.stats().pubnub_subscribes >= 2).await;
    fake.motion(28, true);
    h.event_until(&id, "person", 10).await;
    fake.ding(28);
    h.event_until(&id, "visitor", 10).await;

    // The RTSP logins turned over, the streams dropped: read again.
    let before = sub.frames_total();
    fake.rotate(false);
    fake.drop_streams();
    until("frames again with the new login", 40, || sub.frames_total() > before + 20).await;
    assert!(
        fake.stats().camera.refused + fake.stats().panel.refused >= 1,
        "the old login was refused"
    );

    // Revoked: auth_failed; signed in again with Vivint's code.
    fake.revoke();
    h.camera_until(&id, "auth_failed", 30, |c| c["status"] == "auth_failed").await;
    let pw = format!("/v1/cameras/{id}/password");
    let (status, e) = h.call(Method::PUT, &pw, &h.owner, Some(json!({ "password": PASSWORD }))).await;
    assert_eq!(
        (status, e["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("maker_code_needed")),
        "{e}"
    );
    let (status, c) = h
        .call(Method::PUT, &pw, &h.owner, Some(json!({ "password": PASSWORD, "makerCode": CODE })))
        .await;
    assert_eq!(status, StatusCode::OK, "{c}");
    h.camera_until(&id, "online again", 30, |c| c["status"] == "online").await;
    assert!(Login::decode_kept(&h.state.store.camera(&id).unwrap().unwrap().password).is_some());

    let st = fake.stats();
    assert_eq!((st.alarm_requests, st.writes), (0, 0), "never the alarm, never a write");
    let _ = std::fs::remove_dir_all(&dir);
}
