//! Arlo through the hub's API (ADR 0065), against the fake Arlo cloud: the
//! sign-in with Arlo's code through `POST /v1/cameras`, the account's
//! cameras as channels (a base station's and a doorbell on Wi-Fi alone),
//! the kept login (the password sealed with the trusted browser, the
//! newest stored as Arlo turns it over), no video until the owner says
//! (live view and manual recordings refused, no stream registered, no
//! `startStream` asked), "Not now" remembered across a restart, video once
//! on and Arlo's stream stopped soon after nobody watches, motion as an
//! event, Arlo signed out and the sign-in again, Arlo's cloud down.

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use camstead_arlo::Login;
use camstead_arlo::fake::{FakeArlo, Options as FakeOptions};
use camstead_core::api::*;
use camstead_core::clock::SystemClock;
use camstead_core::driver::DriverFactory;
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

async fn hub(dir: &std::path::Path, fake: &FakeArlo) -> Hub {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let notifier: Notifier = Arc::new(|_: &Camera, _: &Event| {});
    let mut arlo = fake.driver_options();
    arlo.timing.linger = Duration::from_millis(300);
    arlo.ping_every = Duration::from_millis(300);
    let factories: Vec<Arc<dyn DriverFactory>> = vec![
        Arc::new(camstead_arlo::ArloFactory::new(arlo)),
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

async fn until_fake(fake: &FakeArlo, what: &str, secs: u64, ok: impl Fn(&camstead_arlo::fake::Stats) -> bool) {
    for _ in 0..secs * 20 {
        if ok(&fake.stats()) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out: {what}: {:?}", fake.stats());
}

fn temp_dir() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("camstead-arlo-test-{}", camstead_core::ids::new_id()))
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
async fn an_arlo_camera_through_the_hub() {
    let fake = FakeArlo::start(FakeOptions::default()).await;
    let o = fake.options().clone();
    let dir = temp_dir();
    let h = hub(&dir, &fake).await;
    let member = h.member().await;

    // The catalog's Arlo entries: a sign-in, and the base station's HomeKit.
    let (_, catalog) = h.call(Method::GET, "/v1/catalog", &h.owner, None).await;
    let arlo = catalog["brands"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["name"] == "Arlo")
        .expect("Arlo listed");
    let preset = arlo["presets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "arlo")
        .expect("the sign-in");
    assert_eq!((preset["signIn"].as_bool(), preset["driver"].as_str()), (Some(true), Some("arlo")));

    // Sign in: Arlo sends a code; a wrong one; then the account's cameras.
    let add = |code: Option<&str>| json!({ "preset": "arlo", "host": "", "username": o.email, "password": o.password, "makerCode": code });
    let (status, e) = h.call(Method::POST, "/v1/cameras", &h.owner, Some(add(None))).await;
    assert_eq!(
        (status, e["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("maker_code_needed")),
        "{e}"
    );
    assert_eq!(e["error"]["details"]["sentTo"], "***00");
    let (status, e) = h.call(Method::POST, "/v1/cameras", &h.owner, Some(add(Some("999999")))).await;
    assert_eq!(
        (status, e["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("maker_code_wrong")),
        "{e}"
    );
    let (status, e) = h.call(Method::POST, "/v1/cameras", &h.owner, Some(add(Some(&o.code)))).await;
    assert_eq!(
        (status, e["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("choose_channel")),
        "{e}"
    );
    let device = &e["error"]["device"];
    assert_eq!(device["kind"], "account");
    assert_eq!(device["channels"].as_array().unwrap().len(), 3);
    assert_eq!(device["channels"][0]["model"], "Pro 3, Home Base");

    // The base station's first camera, as the app adds a chosen channel.
    let (status, cam) = h
        .call(
            Method::POST,
            "/v1/cameras",
            &h.owner,
            Some(json!({ "brand": "arlo", "host": "", "username": o.email, "password": o.password, "channel": 0 })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{cam}");
    let id = cam["id"].as_str().unwrap().to_string();
    assert_eq!(cam["brand"], "arlo");
    assert_eq!(cam["host"], camstead_arlo::account_host(&o.email));
    assert_eq!(cam["cloudVideo"], "ask");
    assert_eq!(cam["capabilities"]["cloudVideo"], "arlo");
    assert_eq!(fake.stats().codes_sent, 1, "one code for the whole add");
    // Kept: the login (the password with the device id and the trusted
    // browser), never as typed; nothing of it outside the sealed password.
    let stored = h.stored_password(&id);
    assert_ne!(stored, o.password);
    let login = Login::decode_kept(&stored).unwrap();
    assert!(login.bt.is_some());
    let record = h.state.store.camera(&id).unwrap().unwrap();
    assert!(
        !record.info_json.contains("keepAsPassword") && !record.info_json.contains(&o.password),
        "{}",
        record.info_json
    );
    // The same channel again: already added.
    let (status, e) = h
        .call(
            Method::POST,
            "/v1/cameras",
            &h.owner,
            Some(json!({ "brand": "arlo", "host": "", "username": o.email, "password": o.password, "channel": 0 })),
        )
        .await;
    assert_eq!((status, e["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("already_added")));

    h.camera_until(&id, "online from Arlo's events", 15, |c| c["status"] == "online")
        .await;
    assert_eq!(
        h.call(Method::GET, &format!("/v1/cameras/{id}/snapshot"), &h.owner, None).await.0,
        StatusCode::OK
    );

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
    assert_eq!(fake.stats().streams_started, 0);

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
    assert_eq!(fake.stats().streams_started, 0);

    // Turned on: its streams play through Arlo's stream.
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
    until("frames from Arlo", 25, || source.frames_total() >= 15).await;
    assert_eq!(fake.stats().streams_started, 1);
    // Nobody watches: the hub's stream stops within seconds, and Arlo's.
    assert_eq!(
        h.call(Method::DELETE, &format!("/v1/live/{session}"), &h.owner, None).await.0,
        StatusCode::NO_CONTENT
    );
    until_fake(&fake, "Arlo's stream stopped", 20, |s| s.playing == 0 && s.streams_stopped >= 1).await;

    // Motion (with a person) is an event.
    until_fake(&fake, "the base station subscribed", 10, |s| {
        s.base_pings.get("FAKEBS0001").copied().unwrap_or(0) >= 1
    })
    .await;
    fake.motion("FAKECAM0001", true, true);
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
    fake.motion("FAKECAM0001", false, false);

    // Arlo drops the session: the hub signs in again by itself, and keeps
    // the trusted browser Arlo turned over.
    let before = Login::decode_kept(&h.stored_password(&id)).unwrap();
    fake.expire();
    let _ = h
        .call(Method::GET, &format!("/v1/cameras/{id}/snapshot?stream=main"), &h.owner, None)
        .await;
    until("the newest login stored", 10, || {
        Login::decode_kept(&h.stored_password(&id))
            .is_some_and(|l| l.bt != before.bt && l.bt.as_deref().is_some_and(|b| b.ends_with(&fake.trust_cookie().unwrap())))
    })
    .await;

    // Off again while watched: the stream stops at once.
    let source = h.state.engine.source(&SourceKey::new(&id, StreamId::Sub)).unwrap();
    let before = source.frames_total();
    let (_, answer) = h
        .call(Method::POST, &format!("/v1/cameras/{id}/live"), &h.owner, Some(live.clone()))
        .await;
    assert!(answer["sessionId"].is_string(), "{answer}");
    until("frames again", 25, || source.frames_total() >= before + 15).await;
    let (status, _) = h.call(Method::PUT, &path, &h.owner, Some(json!({ "on": false }))).await;
    assert_eq!(status, StatusCode::OK);
    until_fake(&fake, "stopped when turned off", 15, |s| s.playing == 0 && s.streams_stopped >= 2).await;
    let started = fake.stats().streams_started;
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(fake.stats().streams_started, started, "no stream starts while off");

    // Signed out in Arlo's app: "Sign in to Arlo again".
    fake.revoke();
    h.camera_until(&id, "auth_failed", 30, |c| c["status"] == "auth_failed").await;
    let pw = format!("/v1/cameras/{id}/password");
    let (status, e) = h.call(Method::PUT, &pw, &h.owner, Some(json!({ "password": o.password }))).await;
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
            Some(json!({ "password": o.password, "makerCode": o.code })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{c}");
    h.camera_until(&id, "online again", 30, |c| c["status"] == "online").await;
    let again = Login::decode_kept(&h.stored_password(&id)).unwrap();
    assert_eq!(again.did, login.did, "the same browser to Arlo");
    assert_eq!(h.camera(&id).await["cloudVideo"], "off", "the answer stays");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn arlo_s_cloud_down_is_offline_soon() {
    let fake = FakeArlo::start(FakeOptions {
        mfa: false,
        ..FakeOptions::default()
    })
    .await;
    let o = fake.options().clone();
    let dir = temp_dir();
    let h = hub(&dir, &fake).await;
    let (status, cam) = h
        .call(
            Method::POST,
            "/v1/cameras",
            &h.owner,
            Some(json!({ "brand": "arlo", "host": "", "username": o.email, "password": o.password, "channel": 2 })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{cam}");
    let id = cam["id"].as_str().unwrap().to_string();
    h.camera_until(&id, "online", 15, |c| c["status"] == "online").await;
    fake.set_down(true);
    fake.expire();
    h.camera_until(&id, "offline while Arlo is down", 90, |c| c["status"] == "offline")
        .await;
    let started = std::time::Instant::now();
    let (status, e) = h
        .call(Method::GET, &format!("/v1/cameras/{id}/snapshot?stream=main"), &h.owner, None)
        .await;
    assert_eq!(
        (status, e["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("maker_cloud_down")),
        "{e}"
    );
    assert!(started.elapsed() < Duration::from_secs(15));
    fake.set_down(false);
    h.camera_until(&id, "online again", 60, |c| c["status"] == "online").await;
    let _ = std::fs::remove_dir_all(&dir);
}
