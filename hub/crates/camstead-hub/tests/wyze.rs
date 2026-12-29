//! Wyze through the hub's API (ADR 0070), against the fake Wyze cloud: the
//! catalog's sign-in with the developer key, `POST /v1/cameras` answering
//! `maker_code_needed` with where the code went, the code answering
//! `choose_channel` with the account's cameras, only the refresh token
//! kept, no live view until the owner says (no stream registered, nothing
//! asked of Wyze), video over Kinesis once on, ended soon after nobody
//! watches, motion and a press as events, a revoked token and the sign-in
//! again (`PUT …/password` with the key, then Wyze's code).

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
use camstead_wyze::Login;
use camstead_wyze::fake::{self, FakeWyze, Options as FakeOptions};
use serde_json::{Value, json};
use tower::ServiceExt;

struct Hub {
    state: AppState,
    app: Router,
    owner: String,
}

async fn hub(dir: &std::path::Path, fake: &FakeWyze) -> Hub {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let notifier: Notifier = Arc::new(|_: &Camera, _: &Event| {});
    let mut opts = fake.driver_options();
    opts.timing.linger = Duration::from_millis(300);
    opts.list_fresh = Duration::from_millis(200);
    opts.recheck_every = Duration::from_millis(800);
    let factories: Vec<Arc<dyn DriverFactory>> = vec![
        Arc::new(camstead_wyze::WyzeFactory::new(opts)),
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

    async fn events_of(&self, id: &str, kind: &str) -> bool {
        for _ in 0..150 {
            let (_, events) = self
                .call(Method::GET, &format!("/v1/events?cameraId={id}"), &self.owner, None)
                .await;
            if events["events"].as_array().unwrap().iter().any(|e| e["kind"] == kind) {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        false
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

async fn until_fake(fake: &FakeWyze, what: &str, secs: u64, ok: impl Fn(&fake::Stats) -> bool) {
    for _ in 0..secs * 20 {
        if ok(&fake.stats()) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out: {what}: {:?}", fake.stats());
}

fn temp_dir() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("camstead-wyze-test-{}", camstead_core::ids::new_id()))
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

fn key() -> Value {
    json!({ "keyId": fake::KEY_ID, "apiKey": fake::API_KEY })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wyze_camera_through_the_hub() {
    let fake = FakeWyze::start(FakeOptions::default()).await;
    let dir = temp_dir();
    let h = hub(&dir, &fake).await;

    // The catalog's Wyze lines: its cloud's sign-in with the developer key
    // first, then the RTSP firmware.
    let (_, catalog) = h.call(Method::GET, "/v1/catalog", &h.owner, None).await;
    let wyze = catalog["brands"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["name"] == "Wyze")
        .expect("Wyze listed");
    let p = &wyze["presets"][0];
    assert_eq!(
        (p["id"].as_str(), p["driver"].as_str()),
        (Some("wyze-cloud"), Some("wyze")),
        "{wyze}"
    );
    assert_eq!((p["signIn"].as_bool(), p["makerKey"].as_bool()), (Some(true), Some(true)));
    assert!(
        wyze["presets"].as_array().unwrap().iter().any(|p| p["id"] == "wyze"),
        "the RTSP preset stays"
    );

    // The email, password and key: Wyze's text; its code: the cameras.
    let add = |code: Option<&str>, channel: Option<u8>| {
        json!({ "preset": "wyze-cloud", "host": "", "username": fake::EMAIL, "password": fake::PASSWORD,
                "channel": channel, "makerCode": code, "makerKey": key() })
    };
    let (status, e) = h.call(Method::POST, "/v1/cameras", &h.owner, Some(add(None, None))).await;
    assert_eq!(
        (status, e["error"]["code"].as_str(), e["error"]["details"]["sentTo"].as_str()),
        (StatusCode::CONFLICT, Some("maker_code_needed"), Some("***89")),
        "{e}"
    );
    let (status, e) = h.call(Method::POST, "/v1/cameras", &h.owner, Some(add(Some("000000"), None))).await;
    assert_eq!(
        (status, e["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("maker_code_wrong")),
        "{e}"
    );
    let (status, e) = h
        .call(Method::POST, "/v1/cameras", &h.owner, Some(add(Some(fake::CODE), None)))
        .await;
    assert_eq!(
        (status, e["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("choose_channel")),
        "{e}"
    );
    assert_eq!(e["error"]["device"]["kind"], "account");
    let channels = e["error"]["device"]["channels"].as_array().unwrap().clone();
    assert_eq!(channels.len(), 4, "the plug left out");
    assert_eq!(channels[2]["name"], "Front Porch");

    // The porch camera, as the app adds a chosen channel (from 1 with a preset).
    let (status, cam) = h.call(Method::POST, "/v1/cameras", &h.owner, Some(add(None, Some(3)))).await;
    assert_eq!(status, StatusCode::CREATED, "{cam}");
    let id = cam["id"].as_str().unwrap().to_string();
    assert_eq!(cam["brand"], "wyze");
    assert_eq!(cam["host"], camstead_wyze::account_host(fake::EMAIL));
    assert_eq!(cam["model"], "Cam v3");
    assert_eq!(
        (cam["cloudVideo"].as_str(), cam["capabilities"]["cloudVideo"].as_str()),
        (Some("ask"), Some("wyze"))
    );
    assert_eq!(fake.stats().sign_ins, 1, "one sign-in for the whole add");
    // Kept: Wyze's refresh token, nowhere else in the clear, no password or key.
    let stored = h.stored_password(&id);
    let login = Login::decode_kept(&stored).unwrap();
    assert_eq!(fake.refresh_tokens(), vec![login.rt.clone()]);
    let record = h.state.store.camera(&id).unwrap().unwrap();
    assert!(!record.info_json.contains("keepAsPassword") && !record.info_json.contains(&login.rt));
    assert!(!record.info_json.contains(fake::API_KEY) && !stored.contains(fake::PASSWORD));
    h.camera_until(&id, "online from Wyze's events", 15, |c| c["status"] == "online")
        .await;
    assert_eq!(
        h.call(Method::GET, &format!("/v1/cameras/{id}/snapshot"), &h.owner, None).await.0,
        StatusCode::OK
    );

    // No live view before the owner says.
    let live = json!({ "stream": "sub", "sdp": offer() });
    let (status, e) = h
        .call(Method::POST, &format!("/v1/cameras/{id}/live"), &h.owner, Some(live.clone()))
        .await;
    assert_eq!(
        (status, e["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("cloud_video_off")),
        "{e}"
    );
    assert!(h.state.engine.source(&SourceKey::new(&id, StreamId::Sub)).is_none());
    assert!(fake.stats().streams.is_empty());

    // On: video over Kinesis; the view ends soon after nobody watches.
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
    until("frames from Wyze", 25, || source.frames_total() >= 15).await;
    assert_eq!(
        h.call(Method::DELETE, &format!("/v1/live/{session}"), &h.owner, None).await.0,
        StatusCode::NO_CONTENT
    );
    until_fake(&fake, "Wyze's view ended", 20, |s| s.kvs_viewers >= 1 && s.kvs_now == 0).await;
    assert_eq!(fake.stats().streams.get(fake::BATTERY), None, "the battery camera never asked for");

    // Motion with a person, and the doorbell's press.
    fake.motion(fake::CAM, true);
    assert!(h.events_of(&id, "person").await, "the event as a person");
    let (status, door) = h.call(Method::POST, "/v1/cameras", &h.owner, Some(add(None, Some(2)))).await;
    assert_eq!(status, StatusCode::CREATED, "{door}");
    let door = door["id"].as_str().unwrap().to_string();
    h.camera_until(&door, "the doorbell online", 15, |c| c["status"] == "online").await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    fake.ding(fake::DOORBELL);
    assert!(h.events_of(&door, "visitor").await, "the press as a visitor");

    // The access token refused: refreshed, the newest refresh token stored.
    fake.expire();
    h.camera_until(&id, "the login turned over", 30, |_| h.stored_password(&id) != stored)
        .await;
    let turned = Login::decode_kept(&h.stored_password(&id)).unwrap();
    assert_eq!(fake.refresh_tokens(), vec![turned.rt.clone()]);

    // Revoked: "Sign in to Wyze again": the password and key, then the code.
    fake.revoke();
    h.camera_until(&id, "auth_failed", 40, |c| c["status"] == "auth_failed").await;
    let pw = format!("/v1/cameras/{id}/password");
    let (status, e) = h
        .call(
            Method::PUT,
            &pw,
            &h.owner,
            Some(json!({ "password": fake::PASSWORD, "makerKey": key() })),
        )
        .await;
    assert_eq!(
        (status, e["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("maker_code_needed")),
        "{e}"
    );
    let (status, c) = h
        .call(
            Method::PUT,
            &pw,
            &h.owner,
            Some(json!({ "password": fake::PASSWORD, "makerKey": key(), "makerCode": fake::CODE })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{c}");
    h.camera_until(&id, "online again", 30, |c| c["status"] == "online").await;
    let again = Login::decode_kept(&h.stored_password(&id)).unwrap();
    assert_ne!(again.rt, turned.rt);
    assert_eq!(again.pid, login.pid, "the same phone to Wyze");
    assert_eq!(h.camera(&id).await["cloudVideo"], "on", "the answer stays");
    assert_eq!(fake.stats().bad_signatures, 0);
    let _ = std::fs::remove_dir_all(&dir);
}
