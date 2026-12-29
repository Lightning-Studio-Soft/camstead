//! An external driver end to end through the hub API: the Rust sample
//! (`camstead-driver-sdk`'s example) runs as a real child process. Its
//! stream points at a closed port, so cameras are "online" through their
//! events alone, as with a camera whose video is down.

use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use camstead_core::api::{Camera, Event, StreamId};
use camstead_core::clock::SystemClock;
use camstead_core::driver::DriverFactory;
use camstead_extdriver::{DriverCommand, ExtFactory};
use camstead_hub::cameras::Notifier;
use camstead_hub::net::Interfaces;
use camstead_hub::state::AppState;
use camstead_hub::{HubOptions, api};
use camstead_media::SourceKey;
use serde_json::{Value, json};
use tower::ServiceExt;

const STREAM: &str = "rtsp://127.0.0.1:9/qa";
const STALE: &str = "rtsp://127.0.0.1:9/old";

/// The Rust sample, built if it's stale.
fn sample() -> PathBuf {
    let hub = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let status = Command::new(env!("CARGO"))
        .current_dir(hub)
        .args(["build", "-q", "-p", "camstead-driver-sdk", "--example", "sample"])
        .status()
        .expect("cargo runs");
    assert!(status.success(), "building the sample driver");
    let exe = std::env::current_exe().unwrap();
    exe.parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("examples")
        .join(format!("sample{}", std::env::consts::EXE_SUFFIX))
}

async fn start_sample() -> Arc<ExtFactory> {
    let cmd = DriverCommand {
        program: sample(),
        args: Vec::new(),
        envs: vec![
            ("SAMPLE_EVENT_SECONDS".into(), "0.3".into()),
            ("SAMPLE_CAMERAS".into(), "127.0.0.1".into()),
        ],
    };
    ExtFactory::start(cmd, &["reolink", "rtsp"]).await.expect("the sample starts")
}

struct Hub {
    state: AppState,
    app: Router,
}

async fn hub(dir: &Path, driver: Arc<ExtFactory>) -> Hub {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let notifier: Notifier = Arc::new(|_: &Camera, _: &Event| {});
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
        factories: vec![driver as Arc<dyn DriverFactory>],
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
    Hub { state, app }
}

impl Hub {
    async fn call(&self, method: Method, path: &str, token: &str, body: Option<Value>) -> (StatusCode, Value, Vec<u8>) {
        let req = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {token}"));
        let req = match body {
            Some(b) => req.header("content-type", "application/json").body(Body::from(b.to_string())),
            None => req.body(Body::empty()),
        }
        .unwrap();
        let resp = self.app.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap().to_vec();
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null), bytes)
    }

    /// Pairs a phone (the first one is the owner).
    async fn pair(&self) -> String {
        let link = api::next_pairing_code(&self.state).unwrap().uri;
        let code = link.split("&c=").nth(1).unwrap().split('&').next().unwrap().to_string();
        let req = Request::builder()
            .method(Method::POST)
            .uri("/v1/pair")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({ "code": code, "deviceName": "Owner", "platform": "android" }).to_string(),
            ))
            .unwrap();
        let resp = self.app.clone().oneshot(req).await.unwrap();
        let body: Value = serde_json::from_slice(&axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap()).unwrap();
        body["token"].as_str().unwrap().to_string()
    }

    async fn status(&self, token: &str, id: &str) -> String {
        let (_, cam, _) = self.call(Method::GET, &format!("/v1/cameras/{id}"), token, None).await;
        cam["status"].as_str().unwrap_or_default().to_string()
    }

    async fn motion_events(&self, token: &str, id: &str) -> usize {
        let (_, page, _) = self.call(Method::GET, &format!("/v1/events?cameraId={id}"), token, None).await;
        page["events"]
            .as_array()
            .map_or(0, |e| e.iter().filter(|e| e["kind"] == "motion").count())
    }
}

async fn until<F: std::future::Future<Output = bool>>(what: &str, secs: u64, f: impl Fn() -> F) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(secs);
    while tokio::time::Instant::now() < deadline {
        if f().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("timed out waiting for {what}");
}

struct TempDir(PathBuf);
impl TempDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("camstead-extdriver-test-{}", camstead_core::ids::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Kills the driver the way a crash would: no shutdown, no goodbye.
fn kill(pid: u32) {
    #[cfg(unix)]
    // SAFETY: kill(2) on a child process id this test started.
    assert_eq!(unsafe { libc::kill(pid as i32, libc::SIGKILL) }, 0);
    #[cfg(windows)]
    {
        let killed = Command::new("taskkill")
            .args(["/F", "/PID", &pid.to_string()])
            .stdout(std::process::Stdio::null())
            .status()
            .expect("taskkill runs");
        assert!(killed.success(), "taskkill /F /PID {pid}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_external_driver_through_the_api_survives_a_crash() {
    let dir = TempDir::new();
    let driver = start_sample().await;
    let h = hub(&dir.0, Arc::clone(&driver)).await;
    let owner = h.pair().await;

    // Discovery: the driver's own search, named with its brand.
    let (status, found, _) = h.call(Method::GET, "/v1/discovery", &owner, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        found["devices"],
        json!([{ "host": "127.0.0.1", "brand": "sample", "name": "Test pattern", "model": "Sample 1", "added": false }])
    );

    // Added by address: the driver recognises it (probe), and checks the password.
    let add = |pw: &str| json!({ "host": "127.0.0.1", "username": "admin", "password": pw, "mainUrl": STREAM });
    let (status, err, _) = h.call(Method::POST, "/v1/cameras", &owner, Some(add("wrong"))).await;
    assert_eq!(
        (status, err["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("camera_auth_failed")),
        "{err}"
    );
    let (status, cam, _) = h.call(Method::POST, "/v1/cameras", &owner, Some(add("test-pattern"))).await;
    assert_eq!(status, StatusCode::CREATED, "{cam}");
    assert_eq!((cam["brand"].as_str(), cam["model"].as_str()), (Some("sample"), Some("Sample 1")));
    assert_eq!(cam["name"], "Test pattern");
    let caps = &cam["capabilities"];
    assert_eq!(caps["ptz"]["pan"], true);
    assert_eq!(
        (caps["snapshot"].clone(), caps["siren"].clone(), caps["talk"].clone()),
        (json!(true), json!(true), json!(false))
    );
    assert_eq!(caps["detections"], json!(["motion"]));
    assert_eq!(cam["streams"][0]["id"], "sub");
    let id = cam["id"].as_str().unwrap().to_string();

    // The stream address is kept with the camera; the password isn't.
    let stored = h.state.store.cameras().unwrap();
    assert!(stored[0].info_json.contains(STREAM), "{}", stored[0].info_json);
    assert!(!stored[0].info_json.contains("test-pattern"));

    // Snapshot, PTZ and privacy go to the driver.
    let (status, _, jpeg) = h.call(Method::GET, &format!("/v1/cameras/{id}/snapshot"), &owner, None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(jpeg.starts_with(&[0xff, 0xd8]));
    let (status, _, _) = h
        .call(
            Method::POST,
            &format!("/v1/cameras/{id}/ptz"),
            &owner,
            Some(json!({ "action": "stop" })),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    // Its motion becomes hub events; its events channel makes it online.
    until("a motion event", 15, || async { h.motion_events(&owner, &id).await > 0 }).await;
    until("online", 15, || async { h.status(&owner, &id).await == "online" }).await;
    let (status, cam, _) = h
        .call(
            Method::PUT,
            &format!("/v1/cameras/{id}/privacy"),
            &owner,
            Some(json!({ "on": true })),
        )
        .await;
    assert_eq!((status, cam["status"].as_str()), (StatusCode::OK, Some("privacy")), "{cam}");
    let (status, _, _) = h
        .call(
            Method::PUT,
            &format!("/v1/cameras/{id}/privacy"),
            &owner,
            Some(json!({ "on": false })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);

    // The driver crashes: its camera loses its events, the driver starts
    // again, the camera is restored and its events come back.
    let pid = driver.pid().unwrap();
    kill(pid);
    until("the camera to leave online", 10, || async {
        h.status(&owner, &id).await != "online"
    })
    .await;
    until("a restart", 15, || async { driver.restarts() == 1 }).await;
    assert_ne!(driver.pid(), Some(pid));
    until("online again", 15, || async { h.status(&owner, &id).await == "online" }).await;
    let before = h.motion_events(&owner, &id).await;
    until("new events", 15, || async { h.motion_events(&owner, &id).await > before }).await;
    let (status, _, _) = h
        .call(Method::GET, &format!("/v1/cameras/{id}/snapshot?stream=main"), &owner, None)
        .await;
    assert_eq!(status, StatusCode::OK);

    // Removing the camera closes it in the driver.
    let (status, _, _) = h.call(Method::DELETE, &format!("/v1/cameras/{id}"), &owner, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    driver.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn cameras_come_back_after_a_hub_restart() {
    let dir = TempDir::new();
    let first = start_sample().await;
    let id = {
        let h = hub(&dir.0, Arc::clone(&first)).await;
        let owner = h.pair().await;
        let add = json!({ "host": "127.0.0.1", "username": "admin", "password": "test-pattern", "mainUrl": STREAM, "brand": "sample" });
        let (status, cam, _) = h.call(Method::POST, "/v1/cameras", &owner, Some(add)).await;
        assert_eq!(status, StatusCode::CREATED, "{cam}");
        cam["id"].as_str().unwrap().to_string()
    };
    first.shutdown().await;
    // The stored stream address went stale (the driver now answers another).
    let store = camstead_store::Store::open(&dir.0.join("hub.db")).unwrap();
    let mut info: Value = serde_json::from_str(&store.cameras().unwrap()[0].info_json).unwrap();
    assert_eq!(info["extra"]["streams"]["sub"]["url"], STREAM, "{info}");
    info["extra"]["streams"]["sub"]["url"] = json!(STALE);
    store.update_camera_info(&id, &info.to_string()).unwrap();
    drop(store);

    // A new hub on the same data, with a new driver process: the camera is
    // restored without the user, from what the hub stored.
    let driver = start_sample().await;
    let h = hub(&dir.0, Arc::clone(&driver)).await;
    // It starts from the stored address; the driver answers within
    // milliseconds, so only the switch is checked.
    let sub = h.state.engine.source(&SourceKey::new(&id, StreamId::Sub)).unwrap();
    let owner = h.pair().await; // a member here: the owner paired with the first hub
    let (_, list, _) = h.call(Method::GET, "/v1/cameras", &owner, None).await;
    assert_eq!(list["cameras"][0]["id"], id.as_str());
    assert_eq!(list["cameras"][0]["brand"], "sample");
    until("online after restore", 15, || async { h.status(&owner, &id).await == "online" }).await;
    assert_eq!(sub.url(), STREAM, "the driver's answer replaced it");
    let (status, _, jpeg) = h.call(Method::GET, &format!("/v1/cameras/{id}/snapshot"), &owner, None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(jpeg.starts_with(&[0xff, 0xd8]));
    until("a motion event", 15, || async { h.motion_events(&owner, &id).await > 0 }).await;
    driver.shutdown().await;
}

#[tokio::test]
async fn a_brand_already_taken_is_refused() {
    let cmd = DriverCommand::new(sample());
    match ExtFactory::start(cmd, &["reolink", "rtsp", "sample"]).await {
        Err(camstead_extdriver::StartError::Brand(m)) => assert!(m.contains("taken"), "{m}"),
        Err(e) => panic!("{e}"),
        Ok(_) => panic!("a second driver took the brand"),
    }
    let missing = DriverCommand::new("/nonexistent/camstead-driver");
    assert!(matches!(
        ExtFactory::start(missing, &[]).await,
        Err(camstead_extdriver::StartError::Spawn(_))
    ));
}
