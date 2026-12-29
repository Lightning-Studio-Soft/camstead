//! The hub's network changed (ADR 0048): the phone it runs on is back on
//! Wi-Fi. Every camera that isn't online is tried again at once, its events
//! and its stream, instead of at the end of its backoff; a camera that
//! answers is left alone.

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use camstead_core::api::*;
use camstead_core::clock::SystemClock;
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, DriverInfo, StreamSource};
use camstead_hub::HubOptions;
use camstead_hub::net::Interfaces;
use camstead_hub::state::AppState;
use futures::StreamExt;
use futures::stream::BoxStream;

/// What the fake camera saw.
#[derive(Default)]
struct Seen {
    /// `events()` calls: the event loop connecting.
    events: AtomicUsize,
    /// RTSP connections to the fake camera: its stream connecting.
    rtsp: AtomicUsize,
    /// `network_changed()` calls on its driver.
    told: AtomicUsize,
    /// It answers: its events stay open.
    answers: AtomicBool,
}

struct NetDriver {
    seen: Arc<Seen>,
    rtsp: String,
}

#[async_trait]
impl CameraDriver for NetDriver {
    fn host(&self) -> &str {
        "10.0.0.7"
    }

    fn stream_source(&self, _stream: StreamId) -> StreamSource {
        StreamSource {
            url: self.rtsp.clone(),
            username: "qa".into(),
            password: "test-pattern".into(),
        }
    }

    fn network_changed(&self) {
        self.seen.told.fetch_add(1, Ordering::SeqCst);
    }

    async fn snapshot(&self, _stream: StreamId) -> Result<bytes::Bytes, DriverError> {
        Err(DriverError::Offline("no answer".into()))
    }

    async fn ptz(&self, _req: &PtzRequest) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("ptz".into()))
    }

    async fn siren(&self, _on: bool, _duration_seconds: Option<u32>) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("siren".into()))
    }

    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        self.seen.events.fetch_add(1, Ordering::SeqCst);
        if self.seen.answers.load(Ordering::SeqCst) {
            Ok(futures::stream::pending().boxed())
        } else {
            Err(DriverError::Offline("no route to host".into()))
        }
    }

    async fn close(&self) {}
}

struct NetFactory {
    seen: Arc<Seen>,
    rtsp: String,
}

#[async_trait]
impl DriverFactory for NetFactory {
    fn brand(&self) -> &'static str {
        "netfake"
    }

    async fn connect(&self, req: &ConnectRequest) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
        let info = DriverInfo {
            name: "Garden".into(),
            model: None,
            firmware: None,
            serial: None,
            capabilities: Capabilities::default(),
            streams: vec![StreamInfo {
                id: StreamId::Sub,
                codec: "h264".into(),
                width: 640,
                height: 360,
                fps: 10,
                bitrate_kbps: 400,
            }],
            channel: None,
            extra: serde_json::json!({}),
            factory_login: false,
        };
        Ok((self.restore(&req.host, "", "", &serde_json::json!({}))?, info))
    }

    fn restore(&self, _host: &str, _u: &str, _p: &str, _x: &serde_json::Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        Ok(Arc::new(NetDriver {
            seen: Arc::clone(&self.seen),
            rtsp: self.rtsp.clone(),
        }))
    }
}

struct Harness {
    state: AppState,
    seen: Arc<Seen>,
    camera: String,
    dir: std::path::PathBuf,
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A hub with one camera that doesn't answer: its RTSP server takes each
/// connection and closes it, so every try fails at once.
async fn harness(answers: bool) -> Harness {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let seen = Arc::new(Seen::default());
    seen.answers.store(answers, Ordering::SeqCst);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let rtsp = format!("rtsp://{}/sub", listener.local_addr().unwrap());
    let s = Arc::clone(&seen);
    tokio::spawn(async move {
        while let Ok((conn, _)) = listener.accept().await {
            s.rtsp.fetch_add(1, Ordering::SeqCst);
            drop(conn);
        }
    });
    let dir = std::env::temp_dir().join(format!("camstead-hub-network-{}", camstead_core::ids::new_id()));
    let state = camstead_hub::start(HubOptions {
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
        factories: vec![Arc::new(NetFactory {
            seen: Arc::clone(&seen),
            rtsp,
        })],
        notifier: Arc::new(|_, _| {}),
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
    let camera = state
        .cameras
        .add(AddCameraRequest {
            host: "10.0.0.7".into(),
            username: "qa".into(),
            password: "test-pattern".into(),
            name: Some("Garden".into()),
            brand: Some("netfake".into()),
            main_url: None,
            sub_url: None,
            channel: None,
            take_over: false,
            preset: None,
            cloud_password: None,
            maker_cloud: false,
            maker_code: None,
            country: None,
            matter_code: None,
            oauth: None,
            maker_key: None,
            moved: None,
        })
        .await
        .unwrap()
        .id;
    Harness { state, seen, camera, dir }
}

async fn eventually(what: &str, within: Duration, mut done: impl FnMut() -> bool) {
    let until = Instant::now() + within;
    while !done() {
        assert!(Instant::now() < until, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_network_change_tries_a_down_camera_again_at_once() {
    let h = harness(false).await;
    // Three failed tries each (at 0, 1 and 3 s): both now wait 5 s more.
    let seen = Arc::clone(&h.seen);
    eventually("three tries", Duration::from_secs(8), || {
        seen.events.load(Ordering::SeqCst) >= 3 && seen.rtsp.load(Ordering::SeqCst) >= 3
    })
    .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let (events, rtsp) = (h.seen.events.load(Ordering::SeqCst), h.seen.rtsp.load(Ordering::SeqCst));
    assert_eq!(h.state.cameras.get(&h.camera).unwrap().status, CameraStatus::Connecting);

    let asked = Instant::now();
    assert_eq!(h.state.cameras.network_changed(), 1, "one camera was down");
    assert_eq!(h.seen.told.load(Ordering::SeqCst), 1, "its driver was told first");
    let seen = Arc::clone(&h.seen);
    eventually("the next tries", Duration::from_secs(4), || {
        seen.events.load(Ordering::SeqCst) > events && seen.rtsp.load(Ordering::SeqCst) > rtsp
    })
    .await;
    assert!(
        asked.elapsed() < Duration::from_secs(2),
        "tried again in {:?}, not after the 5 s wait",
        asked.elapsed()
    );
    assert_eq!(h.state.cameras.get(&h.camera).unwrap().status, CameraStatus::Connecting);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_network_change_leaves_a_camera_that_answers_alone() {
    let h = harness(true).await;
    let (state, camera) = (h.state.clone(), h.camera.clone());
    eventually("the camera online", Duration::from_secs(5), || {
        state.cameras.get(&camera).is_ok_and(|c| c.status == CameraStatus::Online)
    })
    .await;
    assert_eq!(h.state.cameras.network_changed(), 0, "no camera was down");
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(h.seen.events.load(Ordering::SeqCst), 1, "its events session stays open");
    assert_eq!(h.state.cameras.get(&h.camera).unwrap().status, CameraStatus::Online);
}
