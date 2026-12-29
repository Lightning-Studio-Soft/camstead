//! Ivideon through the hub's API (ADR 0101), against the fake Ivideon: the
//! catalog's entry; a wrong password once; the account's cameras as
//! channels; only the refresh token kept as the cameras' password (never
//! the account's password); no video before the owner's yes (ADR 0061),
//! then fMP4 over Ivideon's live-stream WebSocket restreamed and ended
//! when nobody watches; the sign-in revoked (`auth_failed`) and the
//! password given again, which every camera of the account takes.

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
use camstead_ivideon::fake::{EMAIL, FakeIvideon, Options as FakeOptions, PASSWORD, Stats};
use camstead_media::SourceKey;
use serde_json::{Value, json};
use tower::ServiceExt;

struct Hub {
    state: AppState,
    app: Router,
    owner: String,
}

async fn hub(dir: &std::path::Path, fake: &FakeIvideon) -> Hub {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let notifier: Notifier = Arc::new(|_: &Camera, _: &Event| {});
    let mut opts = fake.driver_options();
    opts.timing.linger = Duration::from_millis(500);
    opts.list_fresh = Duration::from_millis(300);
    opts.recheck = Duration::from_secs(1);
    let factories: Vec<Arc<dyn DriverFactory>> = vec![
        Arc::new(camstead_ivideon::IvideonFactory::new(opts)),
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

async fn until_fake(fake: &FakeIvideon, what: &str, secs: u64, ok: impl Fn(&Stats) -> bool) {
    for _ in 0..secs * 20 {
        if ok(&fake.stats()) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out: {what}: {:?}", fake.stats());
}

fn temp_dir() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("camstead-ivideon-test-{}", camstead_core::ids::new_id()))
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
async fn an_ivideon_camera_through_the_hub() {
    let fake = FakeIvideon::start(FakeOptions::default()).await;
    let dir = temp_dir();
    let h = hub(&dir, &fake).await;

    // The catalog's entry: a sign-in.
    let (_, catalog) = h.call(Method::GET, "/v1/catalog", &h.owner, None).await;
    let brand = catalog["brands"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["name"] == "Ivideon")
        .expect("Ivideon listed");
    let preset = &brand["presets"][0];
    assert_eq!(
        (preset["id"].as_str(), preset["signIn"].as_bool(), preset["driver"].as_str()),
        (Some("ivideon"), Some(true), Some("ivideon"))
    );
    assert!(preset.get("makerCloud").is_none(), "{preset}");

    let add = |password: &str, extra: Value| {
        let mut v = json!({ "preset": "ivideon", "host": "", "username": EMAIL, "password": password });
        for (k, x) in extra.as_object().unwrap() {
            v[k] = x.clone();
        }
        v
    };
    // A wrong password: refused, sent once.
    let wrong = add("not-the-password", json!({}));
    for _ in 0..2 {
        let (status, e) = h.call(Method::POST, "/v1/cameras", &h.owner, Some(wrong.clone())).await;
        assert_eq!(
            (status, e["error"]["code"].as_str()),
            (StatusCode::CONFLICT, Some("camera_auth_failed")),
            "{e}"
        );
    }
    assert_eq!(fake.stats().refused_logins, 1);
    // The password: the account's cameras.
    let (status, e) = h.call(Method::POST, "/v1/cameras", &h.owner, Some(add(PASSWORD, json!({})))).await;
    assert_eq!(
        (status, e["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("choose_channel")),
        "{e}"
    );
    let device = &e["error"]["device"];
    assert_eq!(
        (device["kind"].as_str(), device["name"].as_str()),
        (Some("account"), Some("Ivideon"))
    );
    assert_eq!(device["channels"].as_array().unwrap().len(), 3);
    assert_eq!(device["channels"][0]["model"], "Ivideon camera, Shop");

    // Shop floor and Back room, as the app adds chosen channels (from 1).
    let (status, cam) = h
        .call(Method::POST, "/v1/cameras", &h.owner, Some(add(PASSWORD, json!({ "channel": 1 }))))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{cam}");
    let id = cam["id"].as_str().unwrap().to_string();
    assert_eq!((cam["brand"].as_str(), cam["name"].as_str()), (Some("ivideon"), Some("Shop floor")));
    assert_eq!(cam["host"], camstead_ivideon::account_host(EMAIL));
    assert_eq!(cam["cloudVideo"], "ask");
    assert_eq!(cam["capabilities"]["cloudVideo"], "ivideon");
    let (status, back) = h
        .call(Method::POST, "/v1/cameras", &h.owner, Some(add(PASSWORD, json!({ "channel": 2 }))))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{back}");
    let back = back["id"].as_str().unwrap().to_string();
    assert_eq!(fake.stats().logins, 1, "one sign-in for both");
    // Kept: the refresh token's login, never the password or a token.
    let kept = h.stored_password(&id);
    assert!(kept.starts_with("iv1.") && kept != PASSWORD, "the login, not the password");
    let record = h.state.store.camera(&id).unwrap().unwrap();
    for s in fake.secrets().iter().chain([PASSWORD.to_string()].iter()) {
        assert!(!record.info_json.contains(s.as_str()), "a secret in the camera's details");
    }

    h.camera_until(&id, "online", 15, |c| c["status"] == "online").await;
    assert_eq!(
        h.call(Method::GET, &format!("/v1/cameras/{id}/snapshot"), &h.owner, None).await.0,
        StatusCode::OK
    );

    // No live view before the owner says: nothing asked of Ivideon.
    let live = json!({ "stream": "sub", "sdp": offer() });
    let (status, e) = h
        .call(Method::POST, &format!("/v1/cameras/{id}/live"), &h.owner, Some(live.clone()))
        .await;
    assert_eq!(
        (status, e["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("cloud_video_off")),
        "{e}"
    );
    assert!(fake.stats().streams_asked.is_empty());

    // Turned on: Ivideon's live stream, restreamed.
    let path = format!("/v1/cameras/{id}/cloud-video");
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
    until("frames from Ivideon", 40, || source.frames_total() >= 20).await;
    until("its sound", 10, || source.audio_config().is_some()).await;
    // Nobody watches: Ivideon's stream ends.
    assert_eq!(
        h.call(Method::DELETE, &format!("/v1/live/{session}"), &h.owner, None).await.0,
        StatusCode::NO_CONTENT
    );
    until_fake(&fake, "the stream ended", 30, |s| s.streams_open >= 1 && s.streams_now == 0).await;

    // Revoked: auth_failed; the password again for one camera serves both.
    fake.revoke();
    h.camera_until(&id, "auth_failed", 30, |c| c["status"] == "auth_failed").await;
    let pw = format!("/v1/cameras/{id}/password");
    let (status, c) = h.call(Method::PUT, &pw, &h.owner, Some(json!({ "password": PASSWORD }))).await;
    assert_eq!(status, StatusCode::OK, "{c}");
    h.camera_until(&id, "online again", 30, |c| c["status"] == "online").await;
    let renewed = h.stored_password(&id);
    assert!(renewed.starts_with("iv1.") && renewed != kept, "a new login kept");
    until("the other camera stores the new login", 20, || h.stored_password(&back) == renewed).await;
    h.camera_until(&back, "the back room online again", 30, |c| c["status"] == "online")
        .await;
    assert_eq!(h.camera(&id).await["cloudVideo"], "on", "the answer stays");
    assert_eq!(fake.stats().wrong_client, 0);
    let _ = std::fs::remove_dir_all(&dir);
}
