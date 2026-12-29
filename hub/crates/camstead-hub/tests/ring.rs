//! Ring through the hub's API (ADR 0061), against the fake Ring cloud: the
//! sign-in with Ring's code through `POST /v1/cameras`, the account's
//! devices as channels, only the refresh token kept (and the newest one as
//! Ring turns it over), no video until the owner says (live view and
//! manual recordings refused, no stream registered, no ticket asked for),
//! "Not now" remembered across a restart, video once on and Ring's session
//! ended soon after nobody watches, talk refused while off and Ring's
//! speaker switched on and off in the viewer's session once on, a ding as
//! an event, a revoked token and the sign-in again, Ring's cloud down.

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
use camstead_ring::Login;
use camstead_ring::fake::{FakeRing, Options as FakeOptions};
use serde_json::{Value, json};
use tower::ServiceExt;

struct Hub {
    state: AppState,
    app: Router,
    owner: String,
    /// The owner's phone's device id (its live sessions).
    owner_device: String,
}

async fn hub(dir: &std::path::Path, fake: &FakeRing) -> Hub {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let notifier: Notifier = Arc::new(|_: &Camera, _: &Event| {});
    let mut ring = camstead_ring::driver::Options::at(&fake.url());
    ring.linger = Duration::from_millis(300);
    ring.poll_every = Duration::from_millis(200);
    let factories: Vec<Arc<dyn DriverFactory>> = vec![
        Arc::new(camstead_ring::RingFactory::new(ring)),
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
        owner_device: String::new(),
    };
    (h.owner, h.owner_device) = h.pair("Owner").await;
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

    /// A paired phone's token and device id.
    async fn pair(&self, name: &str) -> (String, String) {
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
        (
            v["token"].as_str().unwrap().to_string(),
            v["deviceId"].as_str().unwrap().to_string(),
        )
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

    /// The camera, once `ok` says so (`secs` at most).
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

/// Waits for the fake Ring cloud to say so; says what it saw if it doesn't.
async fn until_fake(fake: &FakeRing, what: &str, secs: u64, ok: impl Fn(&camstead_ring::fake::Stats) -> bool) {
    for _ in 0..secs * 20 {
        if ok(&fake.stats()) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out: {what}: {:?}", fake.stats());
}

fn temp_dir() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("camstead-ring-test-{}", camstead_core::ids::new_id()))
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
async fn a_ring_doorbell_through_the_hub() {
    let fake = FakeRing::start(FakeOptions::default()).await;
    let o = fake.options().clone();
    let dir = temp_dir();
    let h = hub(&dir, &fake).await;
    let member = h.member().await;

    // The catalog's Ring entry: a sign-in.
    let (_, catalog) = h.call(Method::GET, "/v1/catalog", &h.owner, None).await;
    let ring = catalog["brands"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["name"] == "Ring")
        .expect("Ring listed");
    assert_eq!(ring["presets"][0]["signIn"], true, "{ring}");
    assert_eq!(ring["presets"][0]["driver"], "ring");

    // Sign in: Ring sends a code; a wrong one; then the account's devices.
    let add = |code: Option<&str>| json!({ "preset": "ring", "host": "", "username": o.email, "password": o.password, "makerCode": code });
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
    assert_eq!(device["channels"].as_array().unwrap().len(), 2);

    // The doorbell (channel 1), as the app adds a chosen channel: no code.
    let (status, cam) = h
        .call(
            Method::POST,
            "/v1/cameras",
            &h.owner,
            Some(json!({ "brand": "ring", "host": "", "username": o.email, "password": o.password, "channel": 1 })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{cam}");
    let id = cam["id"].as_str().unwrap().to_string();
    assert_eq!(cam["brand"], "ring");
    assert_eq!(cam["host"], camstead_ring::account_host(&o.email));
    assert_eq!(cam["cloudVideo"], "ask");
    assert_eq!(cam["capabilities"]["cloudVideo"], "ring");
    assert_eq!(cam["capabilities"]["talk"], true, "a doorbell's speaker, through Ring's session");
    assert_eq!(fake.stats().codes_sent, 1, "one code for the whole add");
    // Kept: Ring's refresh token, never the account's password.
    let stored = h.stored_password(&id);
    assert_ne!(stored, o.password);
    let login = Login::decode(&stored).unwrap();
    assert_eq!(fake.refresh_tokens(), vec![login.rt.clone()]);
    let record = h.state.store.camera(&id).unwrap().unwrap();
    assert!(
        !record.info_json.contains("keepAsPassword") && !record.info_json.contains(&login.rt),
        "{}",
        record.info_json
    );
    // The same channel again: already added.
    let (status, e) = h
        .call(
            Method::POST,
            "/v1/cameras",
            &h.owner,
            Some(json!({ "brand": "ring", "host": "", "username": o.email, "password": o.password, "channel": 1 })),
        )
        .await;
    assert_eq!((status, e["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("already_added")));

    h.camera_until(&id, "online from Ring's events", 15, |c| c["status"] == "online")
        .await;
    assert_eq!(
        h.call(Method::GET, &format!("/v1/cameras/{id}/snapshot"), &h.owner, None).await.0,
        StatusCode::OK
    );

    // No video before the owner says: live view and recordings refused,
    // nothing registered, no ticket asked of Ring.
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
    // Talk neither (on a live session as the API keeps one; none can open
    // while off).
    let early = camstead_core::ids::new_id();
    h.state.live.lock().unwrap().insert(
        early.clone(),
        camstead_hub::state::LiveSession {
            device_id: h.owner_device.clone(),
            camera_id: id.clone(),
        },
    );
    let (status, e) = h.call(Method::POST, &format!("/v1/live/{early}/talk"), &h.owner, None).await;
    assert_eq!(
        (status, e["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("cloud_video_off")),
        "{e}"
    );
    h.state.live.lock().unwrap().remove(&early);
    assert_eq!((fake.stats().tickets, fake.stats().live_views), (0, 0));
    assert!(fake.stats().speaker_changes.is_empty());

    // Only an owner or admin answers.
    let path = format!("/v1/cameras/{id}/cloud-video");
    let (status, _) = h.call(Method::PUT, &path, &member, Some(json!({ "on": true }))).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    // "Not now": off, remembered across a restart of the hub.
    let (status, c) = h.call(Method::PUT, &path, &h.owner, Some(json!({ "on": false }))).await;
    assert_eq!((status, c["cloudVideo"].as_str()), (StatusCode::OK, Some("off")), "{c}");
    let (owner, owner_device) = (h.owner.clone(), h.owner_device.clone());
    drop(h);
    let mut h = hub(&dir, &fake).await;
    // The owner's phone, still paired.
    (h.owner, h.owner_device) = (owner, owner_device);
    assert_eq!(h.camera(&id).await["cloudVideo"], "off");
    let (status, e) = h
        .call(Method::POST, &format!("/v1/cameras/{id}/live"), &h.owner, Some(live.clone()))
        .await;
    assert_eq!(
        (status, e["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("cloud_video_off"))
    );
    assert_eq!(fake.stats().tickets, 0);

    // Turned on: its streams play through Ring's session.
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
    until("frames from Ring", 25, || source.frames_total() >= 15).await;
    assert_eq!(fake.stats().live_views, 1);
    // Talk on it: the hub opens Ring's speaker in the same session. This
    // test's viewer never connects its WebRTC, so the hub has no
    // microphone to hear (`talk_not_ready`) and switches the speaker off
    // again (the QA script talks through a real one).
    let (status, e) = h.call(Method::POST, &format!("/v1/live/{session}/talk"), &h.owner, None).await;
    assert_eq!(
        (status, e["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("talk_not_ready")),
        "{e}"
    );
    until_fake(&fake, "Ring's speaker on, then off", 5, |s| s.speaker_changes == [true, false]).await;
    assert_eq!(fake.stats().live_views, 1, "talk joins the session the viewer has");
    // Nobody watches: the hub's stream stops within seconds, and Ring's
    // session with it.
    assert_eq!(
        h.call(Method::DELETE, &format!("/v1/live/{session}"), &h.owner, None).await.0,
        StatusCode::NO_CONTENT
    );
    until_fake(&fake, "Ring's session ended", 20, |s| s.live_now == 0 && s.live_ended >= 1).await;

    // A ding is an event.
    fake.ding(30);
    let mut found = false;
    for _ in 0..100 {
        let (_, events) = h.call(Method::GET, &format!("/v1/events?cameraId={id}"), &h.owner, None).await;
        if events["events"].as_array().unwrap().iter().any(|e| e["kind"] == "visitor") {
            found = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(found, "the ding as a visitor event");

    // Ring turns the token over: the hub keeps the newest.
    fake.expire();
    let _ = h
        .call(Method::GET, &format!("/v1/cameras/{id}/snapshot?stream=main"), &h.owner, None)
        .await;
    until("the newest token stored", 10, || {
        Login::decode(&h.stored_password(&id)).is_some_and(|l| fake.refresh_tokens() == vec![l.rt])
    })
    .await;

    // Off again while watched: the session ends at once.
    let source = h.state.engine.source(&SourceKey::new(&id, StreamId::Sub)).unwrap();
    let before = source.frames_total();
    let (_, answer) = h
        .call(Method::POST, &format!("/v1/cameras/{id}/live"), &h.owner, Some(live.clone()))
        .await;
    assert!(answer["sessionId"].is_string(), "{answer}");
    // The same source counts on from the first session: new frames, from a
    // second Ring session.
    until("frames again", 25, || source.frames_total() >= before + 15).await;
    until_fake(&fake, "a second Ring session", 5, |s| s.live_views == 2 && s.live_now == 1).await;
    let (status, _) = h.call(Method::PUT, &path, &h.owner, Some(json!({ "on": false }))).await;
    assert_eq!(status, StatusCode::OK);
    until_fake(&fake, "ended when turned off", 15, |s| s.live_now == 0 && s.live_ended >= 2).await;
    let views = fake.stats().live_views;
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(fake.stats().live_views, views, "no session starts while off");
    assert!(h.state.engine.source(&SourceKey::new(&id, StreamId::Sub)).is_none());

    // Revoked in Ring's Control Center: "Sign in to Ring again".
    fake.revoke();
    h.camera_until(&id, "auth_failed", 20, |c| c["status"] == "auth_failed").await;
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
    h.camera_until(&id, "online again", 20, |c| c["status"] == "online").await;
    let again = Login::decode(&h.stored_password(&id)).unwrap();
    assert_eq!(again.hid, login.hid, "the same device to Ring");
    assert_eq!(fake.refresh_tokens(), vec![again.rt]);
    assert_eq!(h.camera(&id).await["cloudVideo"], "off", "the answer stays");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ring_s_cloud_down_is_offline_soon() {
    let fake = FakeRing::start(FakeOptions::default()).await;
    let o = fake.options().clone();
    let dir = temp_dir();
    let h = hub(&dir, &fake).await;
    let add = |code: Option<&str>, channel: Option<u8>| json!({ "brand": "ring", "host": "", "username": o.email, "password": o.password, "makerCode": code, "channel": channel });
    h.call(Method::POST, "/v1/cameras", &h.owner, Some(add(None, None))).await;
    let (status, cam) = h
        .call(Method::POST, "/v1/cameras", &h.owner, Some(add(Some(&o.code), Some(0))))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{cam}");
    let id = cam["id"].as_str().unwrap().to_string();
    h.camera_until(&id, "online", 15, |c| c["status"] == "online").await;
    fake.set_down(true);
    h.camera_until(&id, "offline while Ring is down", 40, |c| c["status"] == "offline")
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
    h.camera_until(&id, "online again", 30, |c| c["status"] == "online").await;
    let _ = std::fs::remove_dir_all(&dir);
}
