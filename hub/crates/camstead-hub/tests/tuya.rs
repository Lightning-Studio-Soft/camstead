//! Tuya through the hub's API (ADR 0067), against the fake Tuya cloud: the
//! catalog's cloud entry beside the local one, the project's Access ID and
//! Secret through `POST /v1/cameras` (a wrong secret, no linked camera, the
//! linked account's cameras as channels), the kept login (the Access ID,
//! the secret and the data center, never in the clear outside the sealed
//! password), no video until the owner says (live view and manual
//! recordings refused, no stream registered, no allocation asked), "Not
//! now" remembered across a restart, video once on and Tuya's view closed
//! soon after nobody watches, a person as an event, the secret reset and
//! given again, Tuya's cloud down.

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
use camstead_tuya::Login;
use camstead_tuya::fake::{FakeTuya, Options as FakeOptions};
use serde_json::{Value, json};
use tower::ServiceExt;

const CAMERA: &str = "fakevdevo0000000cam1";

struct Hub {
    state: AppState,
    app: Router,
    owner: String,
}

async fn hub(dir: &std::path::Path, fake: &FakeTuya) -> Hub {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let notifier: Notifier = Arc::new(|_: &Camera, _: &Event| {});
    let mut tuya = fake.driver_options();
    tuya.timing.linger = Duration::from_millis(300);
    tuya.timing.retry_after = Duration::from_millis(500);
    tuya.recheck = Duration::from_secs(2);
    tuya.devices_fresh = Duration::from_millis(500);
    let factories: Vec<Arc<dyn DriverFactory>> = vec![
        Arc::new(camstead_tuya::TuyaFactory::new(tuya)),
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

    async fn member(&self) -> String {
        let (_, invite) = self
            .call(Method::POST, "/v1/invites", &self.owner, Some(json!({ "role": "member" })))
            .await;
        let code = invite["uri"]
            .as_str()
            .unwrap()
            .split("&c=")
            .nth(1)
            .unwrap()
            .split('&')
            .next()
            .unwrap()
            .to_string();
        let req = Request::builder()
            .method(Method::POST)
            .uri("/v1/pair")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({ "code": code, "deviceName": "Member", "platform": "android" }).to_string(),
            ))
            .unwrap();
        let resp = self.app.clone().oneshot(req).await.unwrap();
        let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap();
        serde_json::from_slice::<Value>(&bytes).unwrap()["token"]
            .as_str()
            .unwrap()
            .to_string()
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

    fn stored_password(&self, id: &str) -> String {
        self.state.store.camera(id).unwrap().unwrap().password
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

async fn until_fake(fake: &FakeTuya, what: &str, secs: u64, ok: impl Fn(&camstead_tuya::fake::Stats) -> bool) {
    for _ in 0..secs * 20 {
        if ok(&fake.stats()) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out: {what}: {:?}", fake.stats());
}

fn temp_dir() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("camstead-tuya-test-{}", camstead_core::ids::new_id()))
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
async fn a_tuya_camera_through_the_hub() {
    let fake = FakeTuya::start(FakeOptions::default()).await;
    let o = fake.options().clone();
    let dir = temp_dir();
    let h = hub(&dir, &fake).await;
    let member = h.member().await;

    // The catalog's Tuya entries: the cloud project, beside the ONVIF one.
    let (_, catalog) = h.call(Method::GET, "/v1/catalog", &h.owner, None).await;
    let tuya = catalog["brands"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["name"] == "Tuya")
        .expect("Tuya listed");
    let ids: Vec<&str> = tuya["presets"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|p| p["id"].as_str())
        .collect();
    assert!(ids.contains(&"tuya") && ids.contains(&"tuya-cloud"), "{ids:?}");
    let preset = tuya["presets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "tuya-cloud")
        .unwrap();
    assert_eq!((preset["signIn"].as_bool(), preset["driver"].as_str()), (Some(true), Some("tuya")));

    // A wrong secret, then no camera linked yet, then the account's cameras.
    let add = |secret: &str| json!({ "preset": "tuya-cloud", "host": "", "username": o.access_id, "password": secret });
    let (status, e) = h
        .call(
            Method::POST,
            "/v1/cameras",
            &h.owner,
            Some(add("wrong-secret-of-the-project-00000")),
        )
        .await;
    assert_eq!(
        (status, e["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("camera_auth_failed")),
        "{e}"
    );
    fake.set_unlinked(true);
    let (status, e) = h.call(Method::POST, "/v1/cameras", &h.owner, Some(add(&o.secret))).await;
    assert_eq!(
        (status, e["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("not_in_account")),
        "{e}"
    );
    fake.set_unlinked(false);
    let (status, e) = h.call(Method::POST, "/v1/cameras", &h.owner, Some(add(&o.secret))).await;
    assert_eq!(
        (status, e["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("choose_channel")),
        "{e}"
    );
    let device = &e["error"]["device"];
    assert_eq!((device["kind"].as_str(), device["name"].as_str()), (Some("account"), Some("Tuya")));
    assert_eq!(device["channels"].as_array().unwrap().len(), 2, "the plug isn't a camera");
    assert_eq!(device["channels"][1]["model"], "Video Doorbell");

    // The wired camera, as the app adds a chosen channel (from 1 with a preset).
    let (status, cam) = h
        .call(
            Method::POST,
            "/v1/cameras",
            &h.owner,
            Some(json!({ "preset": "tuya-cloud", "host": "", "username": o.access_id, "password": o.secret, "channel": 1 })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{cam}");
    let id = cam["id"].as_str().unwrap().to_string();
    assert_eq!(cam["brand"], "tuya");
    assert_eq!(cam["name"], "Garage");
    assert_eq!(cam["host"], camstead_tuya::account_host(&o.access_id));
    assert_eq!(cam["cloudVideo"], "ask");
    assert_eq!(cam["capabilities"]["cloudVideo"], "tuya");
    assert_eq!(cam["capabilities"]["snapshot"], false);
    // Kept: the login (the Access ID, the secret, the data center), never
    // as typed; nothing of it outside the sealed password.
    let stored = h.stored_password(&id);
    assert_ne!(stored, o.secret);
    let login = Login::decode(&stored).unwrap();
    assert_eq!((login.secret.as_str(), login.dc.as_str()), (o.secret.as_str(), "us"));
    let record = h.state.store.camera(&id).unwrap().unwrap();
    assert!(
        !record.info_json.contains("keepAsPassword") && !record.info_json.contains(&o.secret),
        "{}",
        record.info_json
    );
    // The same channel again: already added.
    let (status, e) = h
        .call(
            Method::POST,
            "/v1/cameras",
            &h.owner,
            Some(json!({ "brand": "tuya", "host": "", "username": o.access_id, "password": o.secret, "channel": 0 })),
        )
        .await;
    assert_eq!((status, e["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("already_added")));
    h.camera_until(&id, "online from Tuya's list", 15, |c| c["status"] == "online")
        .await;

    // No video before the owner says.
    let live = json!({ "stream": "sub", "sdp": offer() });
    let (status, e) = h
        .call(Method::POST, &format!("/v1/cameras/{id}/live"), &h.owner, Some(live.clone()))
        .await;
    assert_eq!(
        (status, e["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("cloud_video_off")),
        "{e}"
    );
    let (status, e) = h
        .call(
            Method::POST,
            &format!("/v1/cameras/{id}/recording"),
            &h.owner,
            Some(json!({ "stream": "sub" })),
        )
        .await;
    assert_eq!(
        (status, e["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("cloud_video_off")),
        "{e}"
    );
    assert!(h.state.engine.source(&SourceKey::new(&id, StreamId::Sub)).is_none());
    assert!(fake.stats().allocations.is_empty());

    // Only an owner or admin answers; "Not now" is kept across a restart.
    let path = format!("/v1/cameras/{id}/cloud-video");
    let (status, _) = h.call(Method::PUT, &path, &member, Some(json!({ "on": true }))).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, c) = h.call(Method::PUT, &path, &h.owner, Some(json!({ "on": false }))).await;
    assert_eq!((status, c["cloudVideo"].as_str()), (StatusCode::OK, Some("off")), "{c}");
    let owner = h.owner.clone();
    drop(h);
    let mut h = hub(&dir, &fake).await;
    h.owner = owner;
    assert_eq!(h.camera(&id).await["cloudVideo"], "off");
    let (status, _) = h
        .call(Method::POST, &format!("/v1/cameras/{id}/live"), &h.owner, Some(live.clone()))
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(fake.stats().allocations.is_empty());

    // Turned on: its streams play through Tuya's view.
    let (status, c) = h.call(Method::PUT, &path, &h.owner, Some(json!({ "on": true }))).await;
    assert_eq!((status, c["cloudVideo"].as_str()), (StatusCode::OK, Some("on")), "{c}");
    let (status, answer) = h
        .call(Method::POST, &format!("/v1/cameras/{id}/live"), &h.owner, Some(live.clone()))
        .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let session = answer["sessionId"].as_str().unwrap().to_string();
    let source = h
        .state
        .engine
        .source(&SourceKey::new(&id, StreamId::Sub))
        .expect("registered once on");
    until("frames from Tuya", 25, || source.frames_total() >= 15).await;
    assert_eq!(fake.stats().allocations.get(CAMERA).copied(), Some(1));
    // Nobody watches: the hub's stream stops within seconds, and Tuya's view.
    assert_eq!(
        h.call(Method::DELETE, &format!("/v1/live/{session}"), &h.owner, None).await.0,
        StatusCode::NO_CONTENT
    );
    until_fake(&fake, "Tuya's view closed", 20, |s| s.playing == 0).await;

    // A person is an event.
    until_fake(&fake, "the message consumer", 15, |s| s.mq_now >= 1).await;
    fake.motion(CAMERA, true);
    let mut found = false;
    for _ in 0..100 {
        let (_, events) = h.call(Method::GET, &format!("/v1/events?cameraId={id}"), &h.owner, None).await;
        if events["events"].as_array().unwrap().iter().any(|e| e["kind"] == "person") {
            found = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(found, "the motion as a person event");

    // The secret reset on Tuya's platform: auth_failed, then given again.
    fake.revoke();
    h.camera_until(&id, "auth_failed", 30, |c| c["status"] == "auth_failed").await;
    let pw = format!("/v1/cameras/{id}/password");
    let (status, e) = h.call(Method::PUT, &pw, &h.owner, Some(json!({ "password": o.secret }))).await;
    assert_eq!(
        (status, e["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("camera_auth_failed")),
        "the old secret: {e}"
    );
    let (status, c) = h.call(Method::PUT, &pw, &h.owner, Some(json!({ "password": fake.secret() }))).await;
    assert_eq!(status, StatusCode::OK, "{c}");
    h.camera_until(&id, "online again", 30, |c| c["status"] == "online").await;
    let again = Login::decode(&h.stored_password(&id)).unwrap();
    assert_eq!(again.secret, fake.secret());
    assert_eq!(h.camera(&id).await["cloudVideo"], "on", "the answer stays");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tuyas_cloud_down_is_offline_soon() {
    let fake = FakeTuya::start(FakeOptions::default()).await;
    let o = fake.options().clone();
    let dir = temp_dir();
    let h = hub(&dir, &fake).await;
    let (status, cam) = h
        .call(
            Method::POST,
            "/v1/cameras",
            &h.owner,
            Some(json!({ "brand": "tuya", "host": "", "username": o.access_id, "password": o.secret, "channel": 1 })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{cam}");
    let id = cam["id"].as_str().unwrap().to_string();
    h.camera_until(&id, "online", 15, |c| c["status"] == "online").await;
    until_fake(&fake, "the message consumer", 15, |s| s.mq_now >= 1).await;
    let started = std::time::Instant::now();
    fake.set_down(true);
    h.camera_until(&id, "offline while Tuya is down", 30, |c| c["status"] == "offline")
        .await;
    assert!(started.elapsed() < Duration::from_secs(20), "{:?}", started.elapsed());
    fake.set_down(false);
    h.camera_until(&id, "online again", 90, |c| c["status"] == "online").await;
    let _ = std::fs::remove_dir_all(&dir);
}
