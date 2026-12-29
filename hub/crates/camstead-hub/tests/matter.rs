//! Matter cameras through the hub's API (ADR 0063), against the virtual
//! camera (`camstead-matter`'s fake, in another admin's fabric already):
//! the catalog's entry, the add with its setup code (only the kept login
//! stored, never the code), "already added", live video through the
//! camera's WebRTC session only while someone watches, motion and the
//! doorbell as events, a wrong code, and the removal taking the hub's
//! fabric off the camera.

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
use camstead_matter::fake::{FakeCamera, Options as FakeOptions};
use camstead_media::SourceKey;
use serde_json::{Value, json};
use tower::ServiceExt;

struct Hub {
    state: AppState,
    app: Router,
    owner: String,
}

async fn hub(dir: &std::path::Path, port: u16) -> Hub {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let notifier: Notifier = Arc::new(|_: &Camera, _: &Event| {});
    let matter = camstead_matter::Options {
        port,
        poll_every: Duration::from_millis(200),
        linger: Duration::from_millis(300),
        ..camstead_matter::Options::default()
    };
    let factories: Vec<Arc<dyn DriverFactory>> = vec![
        Arc::new(camstead_matter::MatterFactory::new(matter)),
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
        let resp = tokio::time::timeout(Duration::from_secs(60), self.app.clone().oneshot(req))
            .await
            .unwrap_or_else(|_| panic!("{what} took over 60 s"))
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
        self.call(Method::GET, &format!("/v1/cameras/{id}"), None).await.1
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
    std::env::temp_dir().join(format!("camstead-matter-test-{}", camstead_core::ids::new_id()))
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
async fn a_matter_camera_through_the_hub() {
    let cam = FakeCamera::start(FakeOptions::default()).unwrap();
    let dir = temp_dir();
    let h = hub(&dir, cam.addr().port()).await;

    // The catalog's Matter entry asks for the setup code.
    let (_, catalog) = h.call(Method::GET, "/v1/catalog", None).await;
    let matter = catalog["brands"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["name"] == "Matter")
        .expect("Matter listed");
    assert_eq!(matter["presets"][0]["setupCode"], true, "{matter}");
    assert_eq!(matter["presets"][0]["driver"], "matter");

    // A wrong code: refused, nothing kept, the camera's window still open.
    let add = |code: &str| json!({ "preset": "matter", "host": "127.0.0.1", "username": "", "password": "", "matterCode": code });
    let (status, e) = h.call(Method::POST, "/v1/cameras", Some(add("3497-0112-332x"))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{e}");
    let wrong = FakeCamera::start(FakeOptions {
        passcode: 11223344,
        ..FakeOptions::default()
    })
    .unwrap();
    let (status, e) = h.call(Method::POST, "/v1/cameras", Some(add(&wrong.manual_code()))).await;
    assert_eq!(e["error"]["code"], "camera_auth_failed", "{status} {e}");
    assert!(cam.state().window_open);

    // The code the other app shows: added, as a second admin.
    let code = cam.manual_code();
    let (status, c) = h.call(Method::POST, "/v1/cameras", Some(add(&code))).await;
    assert_eq!(status, StatusCode::CREATED, "{c}");
    let id = c["id"].as_str().unwrap().to_string();
    assert_eq!((c["brand"].as_str(), c["host"].as_str()), (Some("matter"), Some("127.0.0.1")));
    assert_eq!(c["model"], "Camstead QA Virtual Camera");
    assert_eq!(cam.state().fabrics, vec!["Other app".to_string(), "Camstead".to_string()]);
    let record = h.state.store.camera(&id).unwrap().unwrap();
    assert!(record.password.starts_with("matter1:"), "the kept login, not the code");
    let passcode = "20202021";
    for secret in [code.as_str(), passcode, "keepAsPassword"] {
        assert!(
            !record.info_json.contains(secret) && !record.password.contains(secret),
            "{secret} kept"
        );
    }
    // The same camera again: already added (by its address).
    cam.open_window();
    let (status, e) = h.call(Method::POST, "/v1/cameras", Some(add(&code))).await;
    assert_eq!(
        (status, e["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("already_added")),
        "{e}"
    );

    for _ in 0..100 {
        if h.camera(&id).await["status"] == "online" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(h.camera(&id).await["status"], "online");
    // A picture with CaptureSnapshot, no WebRTC session for it.
    assert_eq!(
        h.call(Method::GET, &format!("/v1/cameras/{id}/snapshot"), None).await.0,
        StatusCode::OK
    );
    // No WebRTC session while nobody watches.
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(cam.state().offers, 0, "a Matter camera's stream isn't kept warm");

    // Live view: one session with the camera, frames into the engine.
    let (status, answer) = h
        .call(
            Method::POST,
            &format!("/v1/cameras/{id}/live"),
            Some(json!({ "stream": "sub", "sdp": offer() })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let session = answer["sessionId"].as_str().unwrap().to_string();
    let source = h.state.engine.source(&SourceKey::new(&id, StreamId::Sub)).expect("registered");
    until("frames from the camera", 25, || source.frames_total() >= 15).await;
    assert_eq!(cam.state().sessions_now, 1);
    assert_eq!(
        h.call(Method::DELETE, &format!("/v1/live/{session}"), None).await.0,
        StatusCode::NO_CONTENT
    );
    until("the camera's session ended", 25, || {
        let st = cam.state();
        st.sessions_now == 0 && st.sessions_ended >= 1
    })
    .await;

    // Motion and the doorbell.
    cam.motion(true);
    tokio::time::sleep(Duration::from_millis(800)).await;
    cam.motion(false);
    cam.ring();
    let mut kinds = Vec::new();
    for _ in 0..100 {
        let (_, events) = h.call(Method::GET, &format!("/v1/events?cameraId={id}"), None).await;
        kinds = events["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|e| e["kind"].as_str().map(str::to_string))
            .collect::<Vec<_>>();
        if kinds.iter().any(|k| k == "motion") && kinds.iter().any(|k| k == "visitor") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(
        kinds.iter().any(|k| k == "motion") && kinds.iter().any(|k| k == "visitor"),
        "{kinds:?}"
    );

    // Removed here: the hub's fabric leaves the camera; the other app stays.
    let (status, _) = h.call(Method::DELETE, &format!("/v1/cameras/{id}"), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    until("the hub's fabric removed", 10, || {
        cam.state().fabrics == vec!["Other app".to_string()]
    })
    .await;
    let _ = std::fs::remove_dir_all(&dir);
}
