//! go2rtc's other sources through the hub's API (ADR 0090 to 0096),
//! against their fakes. One test binary for all of them (each hub test
//! binary links the whole hub).
//!
//! - ESeeCloud's newer stream (0090): the `eseecloud` preset, a wrong
//!   password once, the camera added and playing, its picture.
//! - GoPro (0091): the `gopro` preset without a login, the camera added,
//!   online from its status, nothing streamed while nobody watches, only
//!   the calls the driver names.
//! - Flussonic (0092): the `flussonic` preset, a wrong login once, its
//!   streams as channels, one added and playing, a face as a person, its
//!   preview, nothing of the login outside the camera's password.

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
use serde_json::{Value, json};
use tower::ServiceExt;

struct Hub {
    state: AppState,
    app: Router,
    owner: String,
}

async fn hub(dir: &std::path::Path, factories: Vec<Arc<dyn DriverFactory>>) -> Hub {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let notifier: Notifier = Arc::new(|_: &Camera, _: &Event| {});
    let mut factories = factories;
    factories.push(Arc::new(camstead_rtsp::RtspFactory));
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

    /// A request whose answer isn't JSON (a picture): its status and bytes.
    async fn raw(&self, method: Method, path: &str) -> (StatusCode, Vec<u8>) {
        let req = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {}", self.owner))
            .body(Body::empty())
            .unwrap();
        let resp = self.app.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let bytes = axum::body::to_bytes(resp.into_body(), 1 << 22).await.unwrap();
        (status, bytes.to_vec())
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
        serde_json::from_slice::<Value>(&bytes).unwrap()["token"]
            .as_str()
            .unwrap()
            .to_string()
    }

    async fn camera_until(&self, id: &str, what: &str, secs: u64, ok: impl Fn(&Value) -> bool) -> Value {
        for _ in 0..secs * 10 {
            let (_, c) = self.call(Method::GET, &format!("/v1/cameras/{id}"), None).await;
            if ok(&c) {
                return c;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("{what}: {}", self.call(Method::GET, &format!("/v1/cameras/{id}"), None).await.1);
    }

    /// The preset in the catalog's brand `brand`.
    async fn preset(&self, brand: &str, id: &str) -> Value {
        let (_, catalog) = self.call(Method::GET, "/v1/catalog", None).await;
        catalog["brands"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["name"] == brand)
            .unwrap_or_else(|| panic!("{brand} listed"))["presets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == id)
            .unwrap_or_else(|| panic!("{id} listed"))
            .clone()
    }

    fn info_json(&self, id: &str) -> String {
        self.state.store.camera(id).unwrap().unwrap().info_json
    }
}

fn temp_dir(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("camstead-{name}-test-{}", camstead_core::ids::new_id()))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eseecloud_newer_stream_through_the_hub() {
    use camstead_bubble::fake::{FakeBubble, Options};
    use std::sync::atomic::Ordering;
    const PASS: &str = "fake-eseecloud-0001";
    let fake = FakeBubble::start(Options {
        livestream: true,
        inputs: 1,
        h265_main: true,
        password: PASS.into(),
        ..Options::default()
    })
    .await;
    let dir = temp_dir("eseecloud");
    let h = hub(&dir, vec![Arc::new(camstead_bubble::BubbleFactory::default())]).await;
    let preset = h.preset("ESeeCloud", "eseecloud").await;
    assert_eq!(preset["driver"].as_str(), Some("bubble"));
    let add = |password: &str| json!({ "preset": "eseecloud", "host": fake.host(), "username": "admin", "password": password });
    for _ in 0..2 {
        let (_, e) = h.call(Method::POST, "/v1/cameras", Some(add("wrong"))).await;
        assert_eq!(e["error"]["code"], "camera_auth_failed", "{e}");
    }
    assert_eq!(fake.stats.refused.load(Ordering::SeqCst), 1, "one wrong login reached the device");
    let (status, c) = h.call(Method::POST, "/v1/cameras", Some(add(PASS))).await;
    assert_eq!(status, StatusCode::CREATED, "{c}");
    assert_eq!(
        (c["brand"].as_str(), c["model"].as_str()),
        (Some("bubble"), Some("ESeeCloud camera"))
    );
    let id = c["id"].as_str().unwrap().to_string();
    assert!(!h.info_json(&id).contains(PASS));
    h.camera_until(&id, "online from its stream", 20, |c| c["status"] == "online").await;
    for _ in 0..100 {
        if fake.stats.frames.load(Ordering::Relaxed) > 30 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(fake.stats.frames.load(Ordering::Relaxed) > 30);
    let (status, jpeg) = h.raw(Method::GET, &format!("/v1/cameras/{id}/snapshot")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(jpeg.starts_with(&[0xff, 0xd8]));
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn gopro_through_the_hub() {
    use camstead_gopro::fake::{FakeGopro, Options};
    let fake = FakeGopro::start(Options::default()).await;
    let dir = temp_dir("gopro");
    let factory = camstead_gopro::GoproFactory::new(camstead_gopro::Options {
        udp_port: 20094,
        presence: Duration::from_millis(500),
        ..camstead_gopro::Options::default()
    });
    let h = hub(&dir, vec![Arc::new(factory)]).await;
    let preset = h.preset("GoPro", "gopro").await;
    assert_eq!(
        (preset["driver"].as_str(), preset["noLogin"].as_bool()),
        (Some("gopro"), Some(true))
    );
    let (status, c) = h
        .call(
            Method::POST,
            "/v1/cameras",
            Some(json!({ "preset": "gopro", "host": fake.host(), "username": "", "password": "" })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{c}");
    assert_eq!((c["brand"].as_str(), c["model"].as_str()), (Some("gopro"), Some("HERO12 Black")));
    let id = c["id"].as_str().unwrap().to_string();
    h.camera_until(&id, "online from its status", 20, |c| c["status"] == "online").await;
    // Opened only while watched or recorded: nothing streams now.
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(!fake.streaming(), "nobody watches, yet the GoPro streams");
    for p in fake.paths() {
        assert!(camstead_gopro::api::USED.contains(&p.as_str()), "the driver asked {p}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn flussonic_through_the_hub() {
    use camstead_flussonic::fake::{FakeFlussonic, Options, PASSWORD, USER};
    let fake = FakeFlussonic::start(Options::default()).await;
    let dir = temp_dir("flussonic");
    let factory = camstead_flussonic::FlussonicFactory::new(camstead_flussonic::Options {
        timing: camstead_flussonic::api::Timing {
            poll: Duration::from_secs(1),
            ..camstead_flussonic::api::Timing::default()
        },
        ..camstead_flussonic::Options::default()
    });
    let h = hub(&dir, vec![Arc::new(factory)]).await;
    let preset = h.preset("Flussonic", "flussonic").await;
    assert_eq!(preset["driver"].as_str(), Some("flussonic"));
    let add = |password: &str, channel: Option<u8>| {
        let mut v = json!({ "preset": "flussonic", "host": fake.host(), "username": USER, "password": password });
        if let Some(c) = channel {
            v["channel"] = json!(c);
        }
        v
    };
    for _ in 0..2 {
        let (_, e) = h.call(Method::POST, "/v1/cameras", Some(add("wrong", None))).await;
        assert_eq!(e["error"]["code"], "camera_auth_failed", "{e}");
    }
    assert_eq!(fake.stats().refused, 1, "one wrong login reached Flussonic");
    let (_, e) = h.call(Method::POST, "/v1/cameras", Some(add(PASSWORD, None))).await;
    assert_eq!(e["error"]["code"], "choose_channel", "{e}");
    assert_eq!(e["error"]["device"]["channels"].as_array().unwrap().len(), 4);
    let (status, c) = h
        .call(
            Method::POST,
            "/v1/cameras",
            Some(json!({ "brand": "flussonic", "host": fake.host(), "username": USER, "password": PASSWORD, "channel": 0 })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{c}");
    assert_eq!((c["brand"].as_str(), c["name"].as_str()), (Some("flussonic"), Some("Front door")));
    let id = c["id"].as_str().unwrap().to_string();
    assert!(!h.info_json(&id).contains(PASSWORD));
    h.camera_until(&id, "online from its stream", 20, |c| c["status"] == "online").await;
    for _ in 0..100 {
        if fake.stats().fragments > 30 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(fake.stats().fragments > 30);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    fake.motion("cam1", true, "face");
    for _ in 0..150 {
        let (_, v) = h.call(Method::GET, &format!("/v1/events?cameraId={id}"), None).await;
        if v["events"].as_array().is_some_and(|a| a.iter().any(|e| e["kind"] == "person")) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let (_, v) = h.call(Method::GET, &format!("/v1/events?cameraId={id}"), None).await;
    assert!(v["events"].as_array().unwrap().iter().any(|e| e["kind"] == "person"), "{v}");
    fake.motion("cam1", false, "face");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn creality_through_the_hub() {
    use camstead_creality::fake::FakeCreality;
    use std::sync::atomic::Ordering;
    let fake = FakeCreality::start().await;
    let dir = temp_dir("creality");
    let h = hub(&dir, vec![Arc::new(camstead_creality::CrealityFactory::default())]).await;
    let preset = h.preset("Creality", "creality").await;
    assert_eq!(
        (preset["driver"].as_str(), preset["noLogin"].as_bool()),
        (Some("creality"), Some(true))
    );
    let (status, c) = h
        .call(
            Method::POST,
            "/v1/cameras",
            Some(json!({ "preset": "creality", "host": fake.host(), "username": "", "password": "" })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{c}");
    assert_eq!((c["brand"].as_str(), c["model"].as_str()), (Some("creality"), Some("Creality K2")));
    let id = c["id"].as_str().unwrap().to_string();
    h.camera_until(&id, "online", 20, |c| c["status"] == "online").await;
    for _ in 0..150 {
        if fake.stats.frames.load(Ordering::Relaxed) > 50 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(fake.stats.frames.load(Ordering::Relaxed) > 50);
    assert_eq!(fake.stats.offers_with_audio.load(Ordering::SeqCst), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn roborock_through_the_hub() {
    use camstead_roborock::fake::{CODE, EMAIL, FakeRoborock, Options, PATTERN};
    let fake = FakeRoborock::start(Options::default()).await;
    let dir = temp_dir("roborock");
    let factory = camstead_roborock::RoborockFactory::new(camstead_roborock::Options {
        cloud: camstead_roborock::cloud::Cloud::at(&fake.base(), fake.trust()),
        presence: Duration::from_millis(300),
        ..camstead_roborock::Options::default()
    });
    let h = hub(&dir, vec![Arc::new(factory)]).await;
    let preset = h.preset("Roborock", "roborock").await;
    assert_eq!(
        (preset["signIn"].as_bool(), preset["makerCloud"].as_str()),
        (Some(true), Some("Roborock"))
    );
    let add = |extra: Value| {
        let mut v = json!({ "preset": "roborock", "host": "", "username": EMAIL, "password": "" });
        for (k, x) in extra.as_object().unwrap() {
            v[k] = x.clone();
        }
        v
    };
    // Without the opt-in nothing is sent.
    let (_, e) = h.call(Method::POST, "/v1/cameras", Some(add(json!({})))).await;
    assert_eq!(e["error"]["code"], "maker_cloud_off", "{e}");
    assert_eq!(fake.stats().codes_sent, 0);
    let (_, e) = h.call(Method::POST, "/v1/cameras", Some(add(json!({ "makerCloud": true })))).await;
    assert_eq!(e["error"]["code"], "maker_code_needed", "{e}");
    let (_, e) = h
        .call(
            Method::POST,
            "/v1/cameras",
            Some(add(json!({ "makerCloud": true, "makerCode": CODE }))),
        )
        .await;
    assert_eq!(e["error"]["code"], "choose_channel", "{e}");
    assert_eq!(e["error"]["device"]["kind"], "account");
    assert_eq!(e["error"]["device"]["channels"].as_array().unwrap().len(), 3);
    let (status, cam) = h
        .call(
            Method::POST,
            "/v1/cameras",
            Some(json!({ "brand": "roborock", "host": "", "username": EMAIL, "password": PATTERN, "makerCloud": true, "channel": 0 })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{cam}");
    assert_eq!(
        (cam["brand"].as_str(), cam["name"].as_str()),
        (Some("roborock"), Some("Downstairs"))
    );
    assert_eq!(cam["host"], camstead_roborock::account_host(EMAIL));
    let id = cam["id"].as_str().unwrap().to_string();
    let record = h.state.store.camera(&id).unwrap().unwrap();
    assert!(camstead_roborock::Login::decode_kept(&record.password).is_some(), "the kept login");
    assert!(record.info_json.contains("\"makerCloud\":true"), "{}", record.info_json);
    for secret in ["LocalKeyS7aaaaaa", "rr-fake-token-0001", PATTERN, "keepAsPassword"] {
        assert!(!record.info_json.contains(secret), "{secret} in {}", record.info_json);
    }
    h.camera_until(&id, "online from the broker", 20, |c| c["status"] == "online").await;
    // On demand: the vacuum's camera stays off while nobody watches.
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(!fake.previewing("fakeDuidS7MaxV01"));
    for (_, m) in fake.stats().methods {
        assert!(camstead_roborock::rpc::CAMERA_METHODS.contains(&m.as_str()), "the vacuum got {m}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
