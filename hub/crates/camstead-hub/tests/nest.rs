//! Google Nest through the hub's API (ADR 0064), against the fake Google:
//! the catalog's OAuth preset, `POST /v1/cameras` answering
//! `maker_consent_needed` with Google's consent page, the address the
//! browser ends on sent back as `oauth.code`, the shared devices as
//! channels, only the refresh token (with the client) kept, no video until
//! the owner says (live view refused, no stream asked of Google), video
//! once on and Google's stream stopped soon after nobody watches, a chime
//! as an event, no talk-back, access revoked and allowed again through
//! `PUT /v1/cameras/{id}/password`.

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
use camstead_nest::Login;
use camstead_nest::fake::{FakeNest, Options as FakeOptions};
use serde_json::{Value, json};
use tower::ServiceExt;

struct Hub {
    state: AppState,
    app: Router,
    owner: String,
    owner_device: String,
}

async fn hub(dir: &std::path::Path, fake: &FakeNest) -> Hub {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let notifier: Notifier = Arc::new(|_: &Camera, _: &Event| {});
    let mut nest = camstead_nest::driver::Options::at(&fake.url());
    nest.add_root(fake.ca_der());
    nest.linger = Duration::from_millis(300);
    nest.pull_wait = Duration::from_secs(1);
    let factories: Vec<Arc<dyn DriverFactory>> = vec![
        Arc::new(camstead_nest::NestFactory::new(nest)),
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

async fn until_fake(fake: &FakeNest, what: &str, secs: u64, ok: impl Fn(&camstead_nest::fake::Stats) -> bool) {
    for _ in 0..secs * 20 {
        if ok(&fake.stats()) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out: {what}: {:?}", fake.stats());
}

fn temp_dir() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("camstead-nest-test-{}", camstead_core::ids::new_id()))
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
async fn a_nest_doorbell_through_the_hub() {
    let fake = FakeNest::start(FakeOptions::default()).await;
    let o = fake.options().clone();
    let dir = temp_dir();
    let h = hub(&dir, &fake).await;

    // The catalog's Nest entry: the owner's own OAuth client.
    let (_, catalog) = h.call(Method::GET, "/v1/catalog", &h.owner, None).await;
    let nest = catalog["brands"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["name"] == "Google Nest")
        .expect("Google Nest listed");
    assert_eq!(nest["presets"][0]["oauth"], true, "{nest}");
    assert_eq!(nest["presets"][0]["driver"], "nest");

    // The form: Google's consent page to open.
    let add = |code: Option<&str>, channel: Option<u8>| {
        json!({
            "preset": "nest", "host": "", "username": o.project, "password": o.client_secret,
            "channel": channel,
            "oauth": { "clientId": o.client_id, "subscription": o.subscription, "code": code },
        })
    };
    let (status, e) = h.call(Method::POST, "/v1/cameras", &h.owner, Some(add(None, None))).await;
    assert_eq!(
        (status, e["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("maker_consent_needed")),
        "{e}"
    );
    let url = e["error"]["details"]["url"].as_str().unwrap().to_string();
    assert!(url.contains("/partnerconnections/") && url.contains(&o.project));
    // What the browser ends on, sent back: the shared devices to choose.
    let back = fake.consent(&url).await.unwrap();
    let (status, e) = h.call(Method::POST, "/v1/cameras", &h.owner, Some(add(Some(&back), None))).await;
    assert_eq!(
        (status, e["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("choose_channel")),
        "{e}"
    );
    assert_eq!(e["error"]["device"]["kind"], "account");
    assert_eq!(e["error"]["device"]["channels"].as_array().unwrap().len(), 2);

    // The doorbell, as the app adds a chosen channel (from 1 with a preset).
    let (status, cam) = h.call(Method::POST, "/v1/cameras", &h.owner, Some(add(None, Some(2)))).await;
    assert_eq!(status, StatusCode::CREATED, "{cam}");
    let id = cam["id"].as_str().unwrap().to_string();
    assert_eq!(cam["brand"], "nest");
    assert_eq!(cam["host"], camstead_nest::account_host(&o.project));
    assert_eq!(cam["name"], "Front Door");
    assert_eq!(cam["cloudVideo"], "ask");
    assert_eq!(cam["capabilities"]["cloudVideo"], "nest");
    assert_eq!(cam["capabilities"]["talk"], false, "Google's API has no talk-back");
    assert_eq!((fake.stats().consents, fake.stats().exchanges), (1, 1));
    // Kept: the refresh token with the client, never as typed, nowhere else.
    let stored = h.stored_password(&id);
    assert_ne!(stored, o.client_secret);
    let login = Login::decode(&stored).unwrap();
    assert_eq!(fake.refresh_tokens(), vec![login.rt.clone()]);
    let record = h.state.store.camera(&id).unwrap().unwrap();
    for secret in ["keepAsPassword", login.rt.as_str(), o.client_secret.as_str(), &stored] {
        assert!(!record.info_json.contains(secret), "{}", record.info_json);
    }
    h.camera_until(&id, "online from Google's events", 20, |c| c["status"] == "online")
        .await;

    // No video before the owner says: live view refused, nothing asked.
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
    assert_eq!(fake.stats().streams, 0);

    // Turned on: its streams play through Google's WebRTC.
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
    until("frames from Google", 25, || source.frames_total() >= 15).await;
    assert_eq!(fake.stats().streams, 1);
    // No talk-back: the camera says so.
    let (status, e) = h.call(Method::POST, &format!("/v1/live/{session}/talk"), &h.owner, None).await;
    assert_eq!(status, StatusCode::CONFLICT, "{e}");
    // Nobody watches: the hub's stream stops within seconds, and Google's.
    assert_eq!(
        h.call(Method::DELETE, &format!("/v1/live/{session}"), &h.owner, None).await.0,
        StatusCode::NO_CONTENT
    );
    until_fake(&fake, "Google's stream stopped", 20, |s| s.streams_now == 0 && s.stopped >= 1).await;

    // A chime is a visitor event.
    fake.chime("fake-doorbell-1");
    let mut found = false;
    for _ in 0..100 {
        let (_, events) = h.call(Method::GET, &format!("/v1/events?cameraId={id}"), &h.owner, None).await;
        if events["events"].as_array().unwrap().iter().any(|e| e["kind"] == "visitor") {
            found = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(found, "the chime as a visitor event");

    // Access removed: "Sign in to Google Nest again".
    fake.revoke();
    // (Events stop on the next pull; the camera's status follows.)
    h.camera_until(&id, "auth_failed", 30, |c| c["status"] == "auth_failed").await;
    let pw = format!("/v1/cameras/{id}/password");
    let (status, e) = h
        .call(Method::PUT, &pw, &h.owner, Some(json!({ "password": "", "oauth": {} })))
        .await;
    assert_eq!(
        (status, e["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("maker_consent_needed")),
        "{e}"
    );
    let back = fake.consent(e["error"]["details"]["url"].as_str().unwrap()).await.unwrap();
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
    let again = Login::decode(&h.stored_password(&id)).unwrap();
    assert_ne!(again.rt, login.rt);
    assert_eq!(again.client, login.client);
    assert_eq!(h.camera(&id).await["cloudVideo"], "on", "the answer stays");
    let _ = std::fs::remove_dir_all(&dir);
}
