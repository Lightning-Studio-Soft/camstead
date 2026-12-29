//! SimpliSafe through the hub's API (ADR 0068), against the fake
//! SimpliSafe cloud: the catalog's sign-in on SimpliSafe's page, `POST
//! /v1/cameras` answering `maker_consent_needed` with the page, the address
//! it ended on sent back as `oauth.code`, the account's cameras as channels
//! (two systems'), only the refresh token kept, no live view until the
//! owner says (no stream registered, nothing asked of SimpliSafe), video
//! once on over FLV and over LiveKit, ended soon after nobody watches,
//! motion as an event, the privacy shutter as privacy mode, a revoked token
//! and the sign-in again (`PUT …/password` with `oauth`).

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
use camstead_simplisafe::Login;
use camstead_simplisafe::fake::{self, FakeSimplisafe, Options as FakeOptions};
use serde_json::{Value, json};
use tower::ServiceExt;

struct Hub {
    state: AppState,
    app: Router,
    owner: String,
}

async fn hub(dir: &std::path::Path, fake: &FakeSimplisafe) -> Hub {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let notifier: Notifier = Arc::new(|_: &Camera, _: &Event| {});
    let mut opts = fake.driver_options();
    opts.timing.linger = Duration::from_millis(300);
    opts.recheck_every = Duration::from_millis(800);
    let factories: Vec<Arc<dyn DriverFactory>> = vec![
        Arc::new(camstead_simplisafe::SimplisafeFactory::new(opts)),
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

async fn until_fake(fake: &FakeSimplisafe, what: &str, secs: u64, ok: impl Fn(&fake::Stats) -> bool) {
    for _ in 0..secs * 20 {
        if ok(&fake.stats()) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out: {what}: {:?}", fake.stats());
}

fn temp_dir() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("camstead-simplisafe-test-{}", camstead_core::ids::new_id()))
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
async fn a_simplisafe_camera_through_the_hub() {
    let fake = FakeSimplisafe::start(FakeOptions::default()).await;
    let dir = temp_dir();
    let h = hub(&dir, &fake).await;

    // The catalog's SimpliSafe entry: a sign-in on its own page.
    let (_, catalog) = h.call(Method::GET, "/v1/catalog", &h.owner, None).await;
    let ss = catalog["brands"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["name"] == "SimpliSafe")
        .expect("SimpliSafe listed");
    assert_eq!(ss["presets"][0]["consent"], true, "{ss}");
    assert_eq!(ss["presets"][0]["driver"], "simplisafe");

    // The email: SimpliSafe's page; the address it ended on: the cameras.
    let add = |code: Option<&str>, channel: Option<u8>| json!({ "preset": "simplisafe", "host": "", "username": fake::EMAIL, "password": "", "channel": channel, "oauth": { "code": code } });
    let (status, e) = h.call(Method::POST, "/v1/cameras", &h.owner, Some(add(None, None))).await;
    assert_eq!(
        (status, e["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("maker_consent_needed")),
        "{e}"
    );
    let url = e["error"]["details"]["url"].as_str().unwrap().to_string();
    let back = fake.browser(&url, fake::EMAIL, fake::PASSWORD).await.unwrap();
    let (status, e) = h
        .call(Method::POST, "/v1/cameras", &h.owner, Some(add(Some("not-a-code-at-all"), None)))
        .await;
    assert_eq!(
        (status, e["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("maker_code_wrong")),
        "{e}"
    );
    let (status, e) = h.call(Method::POST, "/v1/cameras", &h.owner, Some(add(Some(&back), None))).await;
    assert_eq!(
        (status, e["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("choose_channel")),
        "{e}"
    );
    assert_eq!(e["error"]["device"]["kind"], "account");
    assert_eq!(e["error"]["device"]["channels"].as_array().unwrap().len(), 5);
    assert_eq!(e["error"]["device"]["channels"][0]["model"], "SimpliCam, Home");

    // The SimpliCam, as the app adds a chosen channel (from 1 with a preset).
    let (status, cam) = h.call(Method::POST, "/v1/cameras", &h.owner, Some(add(None, Some(1)))).await;
    assert_eq!(status, StatusCode::CREATED, "{cam}");
    let id = cam["id"].as_str().unwrap().to_string();
    assert_eq!(cam["brand"], "simplisafe");
    assert_eq!(cam["host"], camstead_simplisafe::account_host(fake::EMAIL));
    assert_eq!(cam["name"], "Living Room");
    assert_eq!(
        (cam["cloudVideo"].as_str(), cam["capabilities"]["cloudVideo"].as_str()),
        (Some("ask"), Some("simplisafe"))
    );
    assert_eq!(fake.stats().sign_ins, 1, "one sign-in for the whole add");
    // Kept: SimpliSafe's refresh token, nowhere else in the clear.
    let stored = h.stored_password(&id);
    let login = Login::decode_kept(&stored).unwrap();
    assert_eq!(fake.refresh_tokens(), vec![login.rt.clone()]);
    let record = h.state.store.camera(&id).unwrap().unwrap();
    assert!(!record.info_json.contains("keepAsPassword") && !record.info_json.contains(&login.rt));
    h.camera_until(&id, "online from SimpliSafe's events", 15, |c| c["status"] == "online")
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
    assert_eq!((fake.stats().flv_views, fake.stats().live_view_calls), (0, 0));

    // On: video over FLV; the view ends soon after nobody watches.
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
    until("frames from SimpliSafe", 25, || source.frames_total() >= 15).await;
    assert_eq!(
        h.call(Method::DELETE, &format!("/v1/live/{session}"), &h.owner, None).await.0,
        StatusCode::NO_CONTENT
    );
    until_fake(&fake, "SimpliSafe's view ended", 20, |s| s.flv_views == 1 && s.flv_now == 0).await;

    // Motion is an event, with the media server's picture (the shutter is
    // open). Waited for before the owner closes the shutter: the driver
    // reads the camera again right before asking, but a picture asked just
    // before the close can still reach SimpliSafe after it.
    fake.motion("fa1ce000000000000000000000000001");
    let mut found = false;
    for _ in 0..300 {
        let (_, events) = h.call(Method::GET, &format!("/v1/events?cameraId={id}"), &h.owner, None).await;
        if events["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "motion" && e["hasSnapshot"] == true)
        {
            found = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(found, "the event as motion, with its picture");

    // The privacy shutter closed for the alarm's mode: privacy mode.
    fake.set_shutter("fa1ce000000000000000000000000001", true);
    h.camera_until(&id, "privacy", 20, |c| c["status"] == "privacy").await;
    let (status, _) = h
        .call(Method::POST, &format!("/v1/cameras/{id}/live"), &h.owner, Some(live.clone()))
        .await;
    assert_ne!(status, StatusCode::OK, "no live view in privacy mode");
    fake.set_shutter("fa1ce000000000000000000000000001", false);
    h.camera_until(&id, "online again", 20, |c| c["status"] == "online").await;
    assert_eq!(fake.stats().shutter_opened, 0);

    // The Outdoor Camera, over LiveKit through the TURN relay.
    let (status, yard) = h.call(Method::POST, "/v1/cameras", &h.owner, Some(add(None, Some(3)))).await;
    assert_eq!(status, StatusCode::CREATED, "{yard}");
    let yard = yard["id"].as_str().unwrap().to_string();
    assert_eq!(h.camera(&yard).await["capabilities"]["battery"], true);
    h.call(
        Method::PUT,
        &format!("/v1/cameras/{yard}/cloud-video"),
        &h.owner,
        Some(json!({ "on": true })),
    )
    .await;
    let (status, answer) = h
        .call(Method::POST, &format!("/v1/cameras/{yard}/live"), &h.owner, Some(live.clone()))
        .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let source = h.state.engine.source(&SourceKey::new(&yard, StreamId::Sub)).expect("registered");
    until("frames over LiveKit", 25, || source.frames_total() >= 15).await;
    let s2 = answer["sessionId"].as_str().unwrap().to_string();
    h.call(Method::DELETE, &format!("/v1/live/{s2}"), &h.owner, None).await;
    until_fake(&fake, "LiveKit left", 20, |s| s.livekit_now == 0 && s.livekit_left_by_client >= 1).await;
    assert!(fake.turn_stats().relayed_in > 0);

    // Revoked: "Sign in to SimpliSafe again", on its page.
    fake.revoke();
    h.camera_until(&id, "auth_failed", 40, |c| c["status"] == "auth_failed").await;
    let pw = format!("/v1/cameras/{id}/password");
    let (status, e) = h
        .call(Method::PUT, &pw, &h.owner, Some(json!({ "password": "", "oauth": {} })))
        .await;
    assert_eq!(
        (status, e["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("maker_consent_needed")),
        "{e}"
    );
    let back = fake
        .browser(e["error"]["details"]["url"].as_str().unwrap(), fake::EMAIL, fake::PASSWORD)
        .await
        .unwrap();
    let (status, c) = h
        .call(
            Method::PUT,
            &pw,
            &h.owner,
            Some(json!({ "password": "", "oauth": { "code": back } })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{c}");
    h.camera_until(&id, "online again", 30, |c| c["status"] == "online").await;
    let again = Login::decode_kept(&h.stored_password(&id)).unwrap();
    assert_ne!(again.rt, login.rt);
    assert_eq!(fake.refresh_tokens(), vec![again.rt]);
    assert_eq!(h.camera(&id).await["cloudVideo"], "on", "the answer stays");
    let st = fake.stats();
    assert_eq!((st.alarm_requests, st.shutter_opened, st.woken_unwatched), (0, 0, 0));
    let _ = std::fs::remove_dir_all(&dir);
}
