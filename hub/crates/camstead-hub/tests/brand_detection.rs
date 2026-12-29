//! An address typed with a port and no brand (`POST /v1/cameras` with only
//! `host`), against each brand's fake: the hub finds the right driver from
//! the address alone, and a port nothing listens on reads offline. The
//! factories are the hub's own, in `main.rs`'s order (Reolink, Hikvision,
//! Dahua, Xiongmai, ONVIF, Tapo, RTSP): Xiongmai's probe only sees an open
//! port, so it must not claim another brand's (the v1 QA's "Camera is
//! offline" for a fake ONVIF camera at `127.0.0.1:<port>`, 2026-12-04).

#[allow(dead_code)]
#[path = "../../camstead-dahua/tests/fake/mod.rs"]
mod dahua_fake;
#[allow(dead_code)]
#[path = "../../camstead-dvrip/tests/fake/mod.rs"]
mod dvrip_fake;
#[path = "../../camstead-hikvision/tests/fake/mod.rs"]
mod isapi_fake;
#[path = "../../camstead-tapo/tests/fake/mod.rs"]
mod tapo_fake;

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;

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
use camstead_tapo::{Ports, TapoFactory, Timing};
use serde_json::{Value, json};
use tower::ServiceExt;

struct Hub {
    _state: AppState,
    app: Router,
    owner: String,
    dir: std::path::PathBuf,
}

impl Drop for Hub {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A port nothing listens on.
fn closed_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

/// The hub's own drivers that look at an address, in `main.rs`'s order.
/// Tapo's ports are its fake's when one runs, else ports nothing listens
/// on (as on any other brand's camera).
fn factories(tapo: Option<&tapo_fake::Fake>) -> Vec<Arc<dyn DriverFactory>> {
    let doorbell = camstead_udp::bind_std("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let ports = match tapo {
        Some(f) => Ports {
            api: f.api.port(),
            stream: f.stream.port(),
            doorbell,
            ..Ports::default()
        },
        None => Ports {
            api: closed_port(),
            stream: closed_port(),
            doorbell,
            ..Ports::default()
        },
    };
    vec![
        Arc::new(camstead_reolink::ReolinkFactory::new()),
        Arc::new(camstead_hikvision::HikvisionFactory::new()),
        Arc::new(camstead_dahua::DahuaFactory::new()),
        Arc::new(camstead_dvrip::DvripFactory::new()),
        Arc::new(camstead_onvif::OnvifFactory::new()),
        Arc::new(TapoFactory::with(ports, Timing::default())),
        Arc::new(camstead_rtsp::RtspFactory),
    ]
}

async fn hub(factories: Vec<Arc<dyn DriverFactory>>) -> Hub {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let dir = std::env::temp_dir().join(format!("camstead-detect-test-{}", camstead_core::ids::new_id()));
    let notifier: Notifier = Arc::new(|_: &Camera, _: &Event| {});
    let opts = HubOptions {
        data_dir: dir.clone(),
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
        _state: state.clone(),
        app,
        owner: String::new(),
        dir,
    };
    let uri = api::next_pairing_code(&state).unwrap().uri;
    let code = uri.split("&c=").nth(1).unwrap().split('&').next().unwrap().to_string();
    let (status, body) = h
        .call(
            Method::POST,
            "/v1/pair",
            "",
            Some(json!({ "code": code, "deviceName": "Owner", "platform": "android" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    h.owner = body["token"].as_str().unwrap().to_string();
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
        let resp = self.app.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let bytes = axum::body::to_bytes(resp.into_body(), 1 << 22).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    /// Adds `host` as the app does when the owner types only an address:
    /// no brand, no preset, no link.
    async fn add(&self, host: &str, username: &str, password: &str, more: Value) -> (StatusCode, Value) {
        let mut body = json!({ "host": host, "username": username, "password": password });
        if let (Some(b), Some(m)) = (body.as_object_mut(), more.as_object()) {
            b.extend(m.clone());
        }
        let owner = self.owner.clone();
        self.call(Method::POST, "/v1/cameras", &owner, Some(body)).await
    }
}

/// Added, as `brand`.
fn added(status: StatusCode, cam: &Value, brand: &str) {
    assert_eq!(status, StatusCode::CREATED, "{cam}");
    assert_eq!(cam["brand"], brand, "{cam}");
}

#[tokio::test]
async fn an_onvif_camera_at_an_address_and_port() {
    let (_cam, host) = tapo_fake::onvif::start(tapo_fake::onvif::Kind::default()).await;
    let h = hub(factories(None)).await;
    let (status, cam) = h.add(&host, tapo_fake::onvif::USER, tapo_fake::onvif::PASSWORD, json!({})).await;
    added(status, &cam, "onvif");
}

#[tokio::test]
async fn a_xiongmai_camera_at_an_address_and_port() {
    let fake = dvrip_fake::Fake::start(dvrip_fake::Config::default()).await;
    let cfg = fake.config();
    let h = hub(factories(None)).await;
    let (status, cam) = h.add(&fake.host(), &cfg.username, &cfg.password, json!({})).await;
    added(status, &cam, "xiongmai");
}

#[tokio::test]
async fn a_hikvision_camera_at_an_address_and_port() {
    let fake = isapi_fake::Fake::start(isapi_fake::Options::default()).await;
    let host = format!("127.0.0.1:{}", fake.https.unwrap().port());
    let opts = isapi_fake::Options::default();
    let h = hub(factories(None)).await;
    let (status, cam) = h.add(&host, &opts.user, &opts.password, json!({})).await;
    added(status, &cam, "hikvision");
}

#[tokio::test]
async fn a_dahua_camera_at_an_address_and_port() {
    let fake = dahua_fake::Fake::start(dahua_fake::Config::default()).await;
    let cfg = fake.config();
    let h = hub(factories(None)).await;
    let (status, cam) = h.add(&fake.host(), &cfg.username, &cfg.password, json!({})).await;
    added(status, &cam, "dahua");
}

#[tokio::test]
async fn a_tapo_camera_at_an_address_and_port() {
    let fake = tapo_fake::Fake::start(tapo_fake::Config::camera()).await;
    let h = hub(factories(Some(&fake))).await;
    let host = format!("127.0.0.1:{}", fake.api.port());
    let (status, cam) = h.add(&host, "admin", "", json!({ "cloudPassword": tapo_fake::PASSWORD })).await;
    added(status, &cam, "tapo");
}

#[tokio::test]
async fn a_plain_rtsp_server_at_an_address_and_port() {
    use camstead_rtsps::fake::{Codec, FakeCamera, Options};
    let server = FakeCamera::start(Options {
        plain: true,
        streams: vec![("/".into(), Codec::H264)],
        ..Options::default()
    })
    .await;
    let opts = Options::default();
    let h = hub(factories(None)).await;
    let host = format!("127.0.0.1:{}", server.port());
    let (status, cam) = h.add(&host, &opts.username, &opts.password, json!({})).await;
    added(status, &cam, "rtsp");
}

#[tokio::test]
async fn a_port_nothing_listens_on_reads_offline() {
    let h = hub(factories(None)).await;
    let host = format!("127.0.0.1:{}", closed_port());
    let (status, body) = h.add(&host, "admin", "pw", json!({})).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "camera_offline", "{body}");
}

#[tokio::test]
async fn an_rtsp_server_with_nothing_at_its_root_asks_for_the_link() {
    use camstead_rtsps::fake::{Codec, FakeCamera, Options};
    let server = FakeCamera::start(Options {
        plain: true,
        streams: vec![("/live".into(), Codec::H264)],
        ..Options::default()
    })
    .await;
    let opts = Options::default();
    let h = hub(factories(None)).await;
    let host = format!("127.0.0.1:{}", server.port());
    let (status, body) = h.add(&host, &opts.username, &opts.password, json!({})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(body["error"]["message"].as_str().unwrap().contains("link"), "{body}");
}

/// A Tapo with its Camera Account's ONVIF at the port of `onvif` (the fake
/// ONVIF camera's), its local API and stream at its fake's.
fn tapo_with_onvif(tapo: &tapo_fake::Fake, onvif: &str) -> Vec<Arc<dyn DriverFactory>> {
    let port = onvif.rsplit_once(':').unwrap().1.parse().unwrap();
    let mut all = factories(Some(tapo));
    let doorbell = camstead_udp::bind_std("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    all[5] = Arc::new(TapoFactory::with(
        Ports {
            api: tapo.api.port(),
            stream: tapo.stream.port(),
            onvif: port,
            doorbell,
            ..Ports::default()
        },
        Timing::default(),
    ));
    all
}

/// A C100 has only a Camera Account (no TP-Link password): added
/// by its address, it goes to ONVIF and RTSP with that login, as
/// `docs/cameras.md` says, not to Tapo's own login (v1 follow-up,
/// 2026-12-05). Tapo's local API is never asked.
#[tokio::test]
async fn a_tapo_with_only_a_camera_account_by_its_address() {
    let fake = tapo_fake::Fake::start(tapo_fake::Config::camera()).await;
    let (_cam, onvif) = tapo_fake::onvif::start(tapo_fake::onvif::Kind::default()).await;
    let h = hub(tapo_with_onvif(&fake, &onvif)).await;
    let host = format!("127.0.0.1:{}", fake.api.port());
    let (status, cam) = h.add(&host, tapo_fake::onvif::USER, tapo_fake::onvif::PASSWORD, json!({})).await;
    added(status, &cam, "onvif");
    // Added once: the same address again is already here.
    let (status, again) = h
        .add("127.0.0.1", tapo_fake::onvif::USER, tapo_fake::onvif::PASSWORD, json!({}))
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{again}");
    assert_eq!(again["error"]["code"], "already_added", "{again}");
}

/// Found by discovery (`brand: "tapo"`), with no TP-Link password: the
/// same Camera Account path; a wrong Camera Account password is refused.
#[tokio::test]
async fn a_discovered_tapo_with_only_a_camera_account() {
    let fake = tapo_fake::Fake::start(tapo_fake::Config::camera()).await;
    let (_cam, onvif) = tapo_fake::onvif::start(tapo_fake::onvif::Kind::default()).await;
    let h = hub(tapo_with_onvif(&fake, &onvif)).await;
    let (status, body) = h
        .add("127.0.0.1", tapo_fake::onvif::USER, "wrong", json!({ "brand": "tapo" }))
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "camera_auth_failed", "{body}");
    let (status, cam) = h
        .add(
            "127.0.0.1",
            tapo_fake::onvif::USER,
            tapo_fake::onvif::PASSWORD,
            json!({ "brand": "tapo", "cloudPassword": "" }),
        )
        .await;
    added(status, &cam, "onvif");
}
