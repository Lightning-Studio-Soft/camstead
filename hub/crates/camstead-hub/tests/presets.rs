//! Brand presets through the API (ADR 0052): `GET /v1/catalog`, and adding
//! cameras with `preset` against a fake RTSP camera that answers DESCRIBE
//! at the brands' own paths, with a login. It counts every refused login,
//! so the "stop at the first one" rule is checked, not assumed.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use base64::Engine;
use camstead_core::api::*;
use camstead_core::clock::SystemClock;
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, DriverInfo, StreamSource};
use camstead_hub::cameras::Notifier;
use camstead_hub::net::Interfaces;
use camstead_hub::state::AppState;
use camstead_hub::{HubOptions, api};
use futures::stream::BoxStream;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tower::ServiceExt;

const H264: &str = "v=0\r\no=- 0 0 IN IP4 127.0.0.1\r\ns=No Name\r\nc=IN IP4 0.0.0.0\r\nt=0 0\r\nm=video 0 RTP/AVP 96\r\na=control:trackID=0\r\na=rtpmap:96 H264/90000\r\na=fmtp:96 packetization-mode=1; profile-level-id=42C01F; sprop-parameter-sets=Z0LAH9oDgEGwEQAAAwABAAADABSPGDKg,aM4PyA==\r\n";
const H265: &str = "v=0\r\no=- 0 0 IN IP4 127.0.0.1\r\ns=No Name\r\nc=IN IP4 0.0.0.0\r\nt=0 0\r\nm=video 0 RTP/AVP 96\r\na=control:trackID=0\r\na=rtpmap:96 H265/90000\r\n";
const MJPEG: &str =
    "v=0\r\no=- 0 0 IN IP4 127.0.0.1\r\ns=No Name\r\nc=IN IP4 0.0.0.0\r\nt=0 0\r\nm=video 0 RTP/AVP 26\r\na=control:trackID=0\r\n";

const USER: &str = "admin";
const PASS: &str = "Cam-s3cret";

/// What the fake camera saw.
#[derive(Default)]
struct Seen {
    /// DESCRIBEs, by path and query.
    describes: Vec<String>,
    /// Logins it refused.
    refused: u32,
    /// Picture requests (HTTP GETs on the same port, as Foscam's), by path
    /// and query.
    pictures: Vec<String>,
    /// Whether it answers them with a JPEG.
    gives_pictures: bool,
}

const JPEG: &[u8] = b"\xff\xd8\xff\xe0 a picture \xff\xd9";

/// A fake RTSP camera: `paths` (path and query) → SDP. Basic auth with
/// [`USER`]/[`PASS`], unless `login_in_path`: then the path must carry them
/// (Xiongmai) and there's no challenge.
struct FakeCamera {
    port: u16,
    seen: Arc<Mutex<Seen>>,
}

async fn fake_camera(paths: &[(&str, &'static str)], login_in_path: bool) -> FakeCamera {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let paths: Arc<HashMap<String, &'static str>> = Arc::new(paths.iter().map(|(p, s)| (p.to_string(), *s)).collect());
    let seen = Arc::new(Mutex::new(Seen::default()));
    let s = Arc::clone(&seen);
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let paths = Arc::clone(&paths);
            let seen = Arc::clone(&s);
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                loop {
                    let Ok(n) = sock.read(&mut chunk).await else { return };
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    while let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&buf[..end]).into_owned();
                        buf.drain(..end + 4);
                        let reply = if head.starts_with("GET ") {
                            picture(&head, &seen)
                        } else {
                            answer(&head, &paths, &seen, login_in_path).into_bytes()
                        };
                        if sock.write_all(&reply).await.is_err() {
                            return;
                        }
                    }
                }
            });
        }
    });
    FakeCamera { port, seen }
}

fn answer(head: &str, paths: &HashMap<String, &'static str>, seen: &Mutex<Seen>, login_in_path: bool) -> String {
    let mut lines = head.lines();
    let first = lines.next().unwrap_or_default().to_string();
    let headers: Vec<&str> = lines.collect();
    let header = |name: &str| {
        headers.iter().find_map(|l| {
            l.split_once(':')
                .filter(|(k, _)| k.eq_ignore_ascii_case(name))
                .map(|(_, v)| v.trim().to_string())
        })
    };
    let cseq = header("CSeq").unwrap_or_else(|| "1".into());
    let url = first.split(' ').nth(1).unwrap_or_default().to_string();
    if !first.starts_with("DESCRIBE") {
        return format!("RTSP/1.0 200 OK\r\nCSeq: {cseq}\r\nPublic: OPTIONS, DESCRIBE\r\n\r\n");
    }
    // The path and query, as the camera matches them.
    let path = url.splitn(4, '/').nth(3).map(|p| format!("/{p}")).unwrap_or_default();
    let mut s = seen.lock().unwrap();
    s.describes.push(path.clone());
    let challenge = format!("RTSP/1.0 401 Unauthorized\r\nCSeq: {cseq}\r\nWWW-Authenticate: Basic realm=\"cam\"\r\n\r\n");
    if login_in_path {
        let ok = path.contains(&format!("user={USER}&password={PASS}"));
        if !ok {
            s.refused += 1;
            return challenge;
        }
        let key = path.replace(&format!("user={USER}&password={PASS}"), "user={user}&password={pass}");
        return describe_reply(&cseq, &url, paths.get(&key).copied());
    }
    let want = format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(format!("{USER}:{PASS}"))
    );
    match header("Authorization") {
        None => challenge,
        Some(a) if a == want => describe_reply(&cseq, &url, paths.get(&path).copied()),
        Some(_) => {
            s.refused += 1;
            challenge
        }
    }
}

/// A picture over HTTP: Foscam's `CGIProxy.fcgi`, its login in the query.
fn picture(head: &str, seen: &Mutex<Seen>) -> Vec<u8> {
    let target = head.split(' ').nth(1).unwrap_or_default().to_string();
    let mut s = seen.lock().unwrap();
    s.pictures.push(target.clone());
    if !s.gives_pictures {
        return b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".to_vec();
    }
    if !target.contains(&format!("usr={USER}&pwd={PASS}")) {
        s.refused += 1;
        return b"HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"cam\"\r\nContent-Length: 0\r\n\r\n".to_vec();
    }
    let mut out = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\n\r\n",
        JPEG.len()
    )
    .into_bytes();
    out.extend_from_slice(JPEG);
    out
}

fn describe_reply(cseq: &str, url: &str, sdp: Option<&str>) -> String {
    match sdp {
        Some(sdp) => format!(
            "RTSP/1.0 200 OK\r\nCSeq: {cseq}\r\nContent-Base: {url}/\r\nContent-Type: application/sdp\r\nContent-Length: {}\r\n\r\n{sdp}",
            sdp.len()
        ),
        None => format!("RTSP/1.0 404 Not Found\r\nCSeq: {cseq}\r\n\r\n"),
    }
}

// ---------------------------------------------------------------- a fake ONVIF driver

/// Stands in for the ONVIF driver: answers the unauthenticated probe when
/// `answers`, then connects, refuses the login, or hands back links.
#[derive(Clone, Default)]
struct FakeOnvif {
    answers: bool,
    refuse: bool,
    /// What its stream address looks like (a link with a login in it, say).
    main_url: Option<String>,
    connects: Arc<Mutex<u32>>,
    /// Another driver of the hub's, as the brand's native one (`dahua`).
    brand: Option<&'static str>,
    /// A recorder: no channel asked for answers its listing.
    recorder: bool,
    /// The channel each connect asked for.
    channels: Arc<Mutex<Vec<Value>>>,
    /// The preset snapshot URL each connect received.
    snapshots: Arc<Mutex<Vec<Value>>>,
    /// Its connect fails another way (a model it doesn't know).
    fails: bool,
    /// It holds the hub's address out (a Hikvision after five wrong tries).
    locked: bool,
}

struct NoCamera(String);

#[async_trait]
impl CameraDriver for NoCamera {
    fn host(&self) -> &str {
        &self.0
    }
    fn stream_source(&self, _stream: StreamId) -> StreamSource {
        StreamSource {
            url: "rtsp://127.0.0.1:9/onvif".into(),
            username: String::new(),
            password: String::new(),
        }
    }
    async fn snapshot(&self, _stream: StreamId) -> Result<bytes::Bytes, DriverError> {
        Err(DriverError::Unsupported("none".into()))
    }
    async fn ptz(&self, _req: &PtzRequest) -> Result<(), DriverError> {
        Ok(())
    }
    async fn siren(&self, _on: bool, _d: Option<u32>) -> Result<(), DriverError> {
        Err(DriverError::Unsupported("none".into()))
    }
    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        Err(DriverError::Unsupported("none".into()))
    }
    async fn close(&self) {}
}

#[async_trait]
impl DriverFactory for FakeOnvif {
    fn brand(&self) -> &str {
        self.brand.unwrap_or("onvif")
    }
    async fn probe(&self, _host: &str) -> bool {
        self.answers
    }
    async fn connect(&self, req: &ConnectRequest) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
        *self.connects.lock().unwrap() += 1;
        self.channels.lock().unwrap().push(req.options["channel"].clone());
        self.snapshots
            .lock()
            .unwrap()
            .push(req.options[camstead_rtsp::SNAPSHOT_URL].clone());
        if self.refuse || req.password != PASS {
            return Err(DriverError::AuthFailed);
        }
        if self.locked {
            return Err(DriverError::LockedOut(Some(30)));
        }
        if self.fails {
            return Err(DriverError::Unsupported("not a model this driver knows".into()));
        }
        if self.recorder && req.options["channel"].is_null() {
            return Err(DriverError::ChooseChannel(Box::new(DeviceChannels {
                kind: DeviceKind::Nvr,
                name: "NVR".into(),
                model: Some("DHI-NVR4108HS".into()),
                channels: (0..4)
                    .map(|n| DeviceChannel {
                        channel: n,
                        name: format!("Channel {}", n + 1),
                        online: true,
                        model: None,
                        added: false,
                        capabilities: Capabilities::default(),
                    })
                    .collect(),
            })));
        }
        let host = req.host.split(':').next().unwrap_or_default().to_string();
        let info = DriverInfo {
            name: "Tapo C200".into(),
            model: Some("Tp-link C200".into()),
            firmware: None,
            serial: None,
            capabilities: Capabilities {
                ptz: Some(PtzCaps {
                    pan: true,
                    tilt: true,
                    ..Default::default()
                }),
                ..Default::default()
            },
            streams: vec![StreamInfo {
                id: StreamId::Sub,
                codec: "h264".into(),
                width: 640,
                height: 360,
                fps: 0,
                bitrate_kbps: 0,
            }],
            // One camera of a recorder says which, as the real drivers do.
            channel: req.options["channel"].as_u64().and_then(|n| u8::try_from(n).ok()),
            extra: json!({ "device": format!("http://{}/onvif/device_service", req.host), "mainProfile": "p1",
                           "mainUrl": self.main_url.clone().unwrap_or_else(|| format!("rtsp://{host}:554/stream1")) }),
            factory_login: false,
        };
        Ok((Arc::new(NoCamera(host)), info))
    }
    fn restore(&self, host: &str, _u: &str, _p: &str, _x: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        Ok(Arc::new(NoCamera(host.to_string())))
    }
}

// ---------------------------------------------------------------- the hub

struct Hub {
    state: AppState,
    app: Router,
    owner: String,
    _dir: TempDir,
}

struct TempDir(std::path::PathBuf);
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

async fn hub(onvif: Option<FakeOnvif>) -> Hub {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let dir = std::env::temp_dir().join(format!("camstead-presets-test-{}", camstead_core::ids::new_id()));
    let notifier: Notifier = Arc::new(|_: &Camera, _: &Event| {});
    let mut factories: Vec<Arc<dyn DriverFactory>> = Vec::new();
    if let Some(o) = onvif {
        factories.push(Arc::new(o));
    }
    factories.push(Arc::new(camstead_rtsp::RtspFactory));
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
        state,
        app,
        owner: String::new(),
        _dir: TempDir(dir),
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
        let resp = self.app.clone().oneshot(req).await.unwrap();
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

    async fn add(&self, body: Value) -> (StatusCode, Value) {
        self.call(Method::POST, "/v1/cameras", &self.owner, Some(body)).await
    }

    /// Every stored camera's `info_json` and links, as the database has them.
    fn stored(&self) -> String {
        self.state
            .store
            .cameras()
            .unwrap()
            .iter()
            .map(|c| c.info_json.clone())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

fn login(preset: &str, port: u16) -> Value {
    json!({ "preset": preset, "host": format!("127.0.0.1:{port}"), "username": USER, "password": PASS })
}

// ---------------------------------------------------------------- tests

#[tokio::test]
async fn the_catalog_lists_brands_for_owners_and_admins() {
    let h = hub(None).await;
    let (status, body) = h.call(Method::GET, "/v1/catalog", &h.owner, None).await;
    assert_eq!(status, StatusCode::OK);
    let brands = body["brands"].as_array().unwrap();
    assert!(brands.len() > 50, "{} brands", brands.len());
    let tapo = brands.iter().find(|b| b["name"] == "TP-Link Tapo").unwrap();
    assert_eq!(tapo["presets"][0]["id"], "tapo");
    assert_eq!(tapo["presets"][0]["setup"][0], "In the Tapo app: Camera Account");
    let text = body.to_string();
    for template in ["{host}", "{port}", "{ch}", "{user}"] {
        assert!(!text.contains(template), "no address templates in the catalog: {template}");
    }
    assert!(!text.contains("Cisco Meraki"));
    // Ring is added only through Ring's driver, which this hub hasn't: not
    // listed.
    assert!(brands.iter().all(|b| b["name"] != "Ring"), "a preset whose driver the hub lacks");
    let (_, all) = h.call(Method::GET, "/v1/catalog?all=true", &h.owner, None).await;
    assert!(all.to_string().contains("Cisco Meraki"));
    // Who may read it: the permission table in tests/api.rs (owners, admins).
}

#[tokio::test]
async fn a_hikvision_camera_is_added_at_its_own_paths() {
    let cam = fake_camera(&[("/Streaming/Channels/101", H264), ("/Streaming/Channels/102", H264)], false).await;
    let h = hub(None).await;
    let (status, body) = h.add(login("hikvision", cam.port)).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!((body["brand"].as_str(), body["name"].as_str()), (Some("rtsp"), Some("Hikvision")));
    assert_eq!(body["model"], "Hikvision");
    assert_eq!(body["host"], "127.0.0.1");
    let streams: Vec<&str> = body["streams"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_str().unwrap())
        .collect();
    assert_eq!(streams, ["main", "sub"]);
    assert_eq!(cam.seen.lock().unwrap().refused, 0);
    let stored = h.stored();
    assert!(
        stored.contains(&format!("rtsp://127.0.0.1:{}/Streaming/Channels/101", cam.port)),
        "{stored}"
    );
    assert!(stored.contains("\"preset\":\"hikvision\""));
    // The same camera again.
    let (status, body) = h.add(login("hikvision", cam.port)).await;
    assert_eq!(
        (status, body["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("already_added"))
    );
}

#[tokio::test]
async fn a_wrong_password_is_tried_once_and_never_again() {
    let cam = fake_camera(&[("/Streaming/Channels/101", H264), ("/Streaming/Channels/102", H264)], false).await;
    let h = hub(None).await;
    let mut wrong = login("hikvision", cam.port);
    wrong["password"] = json!("wrong");
    let (status, body) = h.add(wrong).await;
    assert_eq!(
        (status, body["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("camera_auth_failed")),
        "{body}"
    );
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("5 wrong tries lock it for 30 min")
    );
    let seen = cam.seen.lock().unwrap();
    assert_eq!(seen.refused, 1, "one refused login, then the hub stopped");
    assert_eq!(
        seen.describes.iter().filter(|p| p.ends_with("102")).count(),
        0,
        "the sub stream wasn't tried"
    );
}

#[tokio::test]
async fn a_dahua_recorders_channels_are_cameras_of_their_own() {
    let cam = fake_camera(
        &[
            ("/cam/realmonitor?channel=3&subtype=0", H264),
            ("/cam/realmonitor?channel=3&subtype=1", H264),
            ("/cam/realmonitor?channel=4&subtype=0", H264),
            ("/cam/realmonitor?channel=4&subtype=1", H264),
        ],
        false,
    )
    .await;
    let h = hub(None).await;
    let mut three = login("dahua-nvr", cam.port);
    three["channel"] = json!(3);
    let (status, body) = h.add(three.clone()).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["name"], "Dahua 3");
    let (status, body) = h.add(three).await;
    assert_eq!(
        (status, body["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("already_added"))
    );
    let mut four = login("dahua-nvr", cam.port);
    four["channel"] = json!(4);
    four["name"] = json!("Back yard");
    let (status, body) = h.add(four).await;
    assert_eq!((status, body["name"].as_str()), (StatusCode::CREATED, Some("Back yard")), "{body}");
    // Out of the recorder's range.
    let mut far = login("dahua-nvr", cam.port);
    far["channel"] = json!(200);
    assert_eq!(h.add(far).await.0, StatusCode::BAD_REQUEST);
    // Discovery doesn't count a recorder's channels as the recorder.
    assert!(h.state.cameras.hosts().iter().all(|(_, ch)| ch.is_some()));
}

#[tokio::test]
async fn each_failure_says_what_went_wrong() {
    let h = hub(None).await;
    // A camera with nothing at Tapo's paths.
    let cam = fake_camera(&[("/live0", H264)], false).await;
    let (status, body) = h.add(login("tapo", cam.port)).await;
    assert_eq!(
        (status, body["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("no_stream")),
        "{body}"
    );
    // Nothing at that address.
    let (_, body) = h.add(login("tapo", 9)).await;
    assert_eq!(body["error"]["code"], "camera_offline", "{body}");
    // MJPEG only.
    let mjpeg = fake_camera(&[("/videoMain", MJPEG), ("/videoSub", MJPEG)], false).await;
    let (_, body) = h.add(login("foscam", mjpeg.port)).await;
    assert_eq!(body["error"]["code"], "unsupported", "{body}");
    // An unknown preset, a bad host.
    assert_eq!(
        h.add(json!({ "preset": "nope", "host": "127.0.0.1", "username": USER, "password": PASS }))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        h.add(json!({ "preset": "tapo", "host": "rtsp://x", "username": USER, "password": PASS }))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    // Reolink's preset is Reolink's own driver (not in this hub).
    let (status, body) = h
        .add(json!({ "preset": "reolink", "host": "127.0.0.1", "username": USER, "password": PASS }))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["error"]["message"].as_str().unwrap().contains("reolink"), "{body}");
}

#[tokio::test]
async fn h265_main_and_h264_sub_both_play() {
    let cam = fake_camera(&[("/stream1", H265), ("/stream2", H264)], false).await;
    let h = hub(None).await;
    let (status, body) = h.add(login("tapo", cam.port)).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let codecs: Vec<(&str, &str)> = body["streams"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| (s["id"].as_str().unwrap(), s["codec"].as_str().unwrap()))
        .collect();
    assert_eq!(codecs, [("main", "h265"), ("sub", "h264")]);
    // Only a main stream at the paths: it's the camera's one stream.
    let one = fake_camera(&[("/Streaming/Channels/101", H265)], false).await;
    let (status, body) = h.add(login("hikvision", one.port)).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["streams"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn onvif_comes_first_where_the_preset_says_and_it_answers() {
    let cam = fake_camera(&[("/stream1", H264), ("/stream2", H264)], false).await;
    let onvif = FakeOnvif {
        answers: true,
        ..Default::default()
    };
    let connects = Arc::clone(&onvif.connects);
    let h = hub(Some(onvif)).await;
    let (status, body) = h.add(login("tapo", cam.port)).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["brand"], "onvif");
    assert!(body["capabilities"]["ptz"]["pan"].as_bool().unwrap());
    assert_eq!(*connects.lock().unwrap(), 1);
    assert!(cam.seen.lock().unwrap().describes.is_empty(), "no RTSP login at all");
    // That camera again, by its preset: already here through ONVIF.
    let (status, body) = h.add(login("tapo", cam.port)).await;
    assert_eq!(
        (status, body["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("already_added"))
    );
}

#[tokio::test]
async fn a_brand_whose_onvif_has_its_own_users_goes_to_rtsp_only() {
    let hik = fake_camera(&[("/Streaming/Channels/101", H264)], false).await;
    let onvif = FakeOnvif {
        answers: true,
        ..Default::default()
    };
    let connects = Arc::clone(&onvif.connects);
    let h = hub(Some(onvif)).await;
    let (status, body) = h.add(login("hikvision", hik.port)).await;
    assert_eq!((status, body["brand"].as_str()), (StatusCode::CREATED, Some("rtsp")), "{body}");
    assert_eq!(*connects.lock().unwrap(), 0, "ONVIF wasn't asked with the admin login");
}

fn native_dahua(f: FakeOnvif) -> FakeOnvif {
    FakeOnvif {
        answers: true,
        brand: Some("dahua"),
        ..f
    }
}

#[tokio::test]
async fn a_dahua_family_camera_goes_to_the_dahua_driver_when_its_api_answers() {
    let cam = fake_camera(&[("/cam/realmonitor?channel=1&subtype=0", H264)], false).await;
    let dahua = native_dahua(FakeOnvif::default());
    let channels = Arc::clone(&dahua.channels);
    let h = hub(Some(dahua)).await;
    // Amcrest runs Dahua's firmware (ADR 0054).
    let (status, body) = h.add(login("amcrest", cam.port)).await;
    assert_eq!((status, body["brand"].as_str()), (StatusCode::CREATED, Some("dahua")), "{body}");
    assert_eq!(
        channels.lock().unwrap().as_slice(),
        [Value::Null],
        "a camera on its own: no channel"
    );
    assert!(cam.seen.lock().unwrap().describes.is_empty(), "no RTSP login");
    // The same again: already here through its driver.
    let (status, body) = h.add(login("amcrest", cam.port)).await;
    assert_eq!(
        (status, body["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("already_added"))
    );
}

#[tokio::test]
async fn a_dahua_recorder_channel_goes_from_1_to_the_drivers_0() {
    let dahua = native_dahua(FakeOnvif {
        recorder: true,
        ..Default::default()
    });
    let channels = Arc::clone(&dahua.channels);
    let h = hub(Some(dahua)).await;
    let mut req = login("dahua-nvr", 1);
    req["channel"] = json!(3);
    let (status, body) = h.add(req).await;
    assert_eq!((status, body["brand"].as_str()), (StatusCode::CREATED, Some("dahua")), "{body}");
    assert_eq!(channels.lock().unwrap().as_slice(), [json!(2)]);
    // A Dahua "camera" that's a recorder: its channels, to choose, with the
    // added one said.
    let (status, body) = h.add(login("dahua", 1)).await;
    assert_eq!(
        (status, body["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("choose_channel")),
        "{body}"
    );
    let listed: Vec<bool> = body["error"]["device"]["channels"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["added"].as_bool().unwrap())
        .collect();
    assert_eq!(listed, [false, false, true, false]);
}

#[tokio::test]
async fn unifi_protect_is_its_drivers_with_the_consoles_api_key() {
    // A console's cameras are its channels (ADR 0056); the stand-in driver
    // takes the key as the password, as the real one does.
    let unifi = FakeOnvif {
        brand: Some("unifi"),
        recorder: true,
        ..Default::default()
    };
    let channels = Arc::clone(&unifi.channels);
    let h = hub(Some(unifi)).await;
    let key = |extra: Value| {
        let mut v = json!({ "host": "127.0.0.1", "username": "api-key", "password": PASS });
        v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        v
    };
    let (status, body) = h.add(key(json!({ "preset": "unifi-protect" }))).await;
    assert_eq!(
        (status, body["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("choose_channel")),
        "{body}"
    );
    // The app adds each chosen camera with the brand and its listed channel.
    let (status, body) = h.add(key(json!({ "brand": "unifi", "channel": 1 }))).await;
    assert_eq!((status, body["brand"].as_str()), (StatusCode::CREATED, Some("unifi")), "{body}");
    assert_eq!(channels.lock().unwrap().as_slice(), [Value::Null, json!(1)]);
    let (_, body) = h.add(key(json!({ "preset": "unifi-protect" }))).await;
    let listed: Vec<bool> = body["error"]["device"]["channels"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["added"].as_bool().unwrap())
        .collect();
    assert_eq!(listed, [false, true, false, false]);
    let (status, body) = h.add(key(json!({ "brand": "unifi", "channel": 1 }))).await;
    assert_eq!(
        (status, body["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("already_added"))
    );
    // A refused key says so.
    let mut wrong = key(json!({ "preset": "unifi-protect" }));
    wrong["password"] = json!("not-the-key");
    let (_, body) = h.add(wrong).await;
    assert_eq!(body["error"]["code"], "camera_auth_failed", "{body}");
}

#[tokio::test]
async fn the_dahua_driver_refusing_the_login_stops_everything() {
    let cam = fake_camera(&[("/cam/realmonitor?channel=1&subtype=0", H264)], false).await;
    let h = hub(Some(native_dahua(FakeOnvif {
        refuse: true,
        ..Default::default()
    })))
    .await;
    let (status, body) = h.add(login("lorex", cam.port)).await;
    assert_eq!(
        (status, body["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("camera_auth_failed"))
    );
    assert!(body["error"]["message"].as_str().unwrap().contains("3 wrong tries"));
    assert!(cam.seen.lock().unwrap().describes.is_empty(), "no second try over RTSP");
}

#[tokio::test]
async fn without_the_dahua_api_the_preset_falls_back_to_rtsp() {
    let cam = fake_camera(
        &[
            ("/cam/realmonitor?channel=1&subtype=0", H264),
            ("/cam/realmonitor?channel=1&subtype=1", H264),
        ],
        false,
    )
    .await;
    // Its API doesn't answer (Imou without CGI), or the driver can't add it.
    for dahua in [
        FakeOnvif {
            brand: Some("dahua"),
            ..Default::default()
        },
        native_dahua(FakeOnvif {
            fails: true,
            ..Default::default()
        }),
    ] {
        let h = hub(Some(dahua)).await;
        let (status, body) = h.add(login("imou", cam.port)).await;
        assert_eq!((status, body["brand"].as_str()), (StatusCode::CREATED, Some("rtsp")), "{body}");
    }
}

#[tokio::test]
async fn the_hikvision_family_goes_to_the_hikvision_driver_and_a_lock_stops_it() {
    let cam = fake_camera(&[("/Streaming/Channels/101", H264), ("/Streaming/Channels/102", H264)], false).await;
    let hik = FakeOnvif {
        answers: true,
        brand: Some("hikvision"),
        ..Default::default()
    };
    let h = hub(Some(hik)).await;
    // HiWatch's line is Hikvision's preset; Ezviz answers ISAPI too.
    for preset in ["hikvision", "ezviz"] {
        let (status, body) = h.add(login(preset, cam.port)).await;
        assert_eq!(
            (status, body["brand"].as_str()),
            (StatusCode::CREATED, Some("hikvision")),
            "{preset}: {body}"
        );
        let id = body["id"].as_str().unwrap();
        assert_eq!(
            h.call(Method::DELETE, &format!("/v1/cameras/{id}"), &h.owner, None).await.0,
            StatusCode::NO_CONTENT
        );
    }
    // Locked out: 429, and no RTSP try with the same login.
    let locked = hub(Some(FakeOnvif {
        answers: true,
        brand: Some("hikvision"),
        locked: true,
        ..Default::default()
    }))
    .await;
    let (status, body) = locked.add(login("lts-platinum", cam.port)).await;
    assert_eq!(
        (status, body["error"]["code"].as_str()),
        (StatusCode::TOO_MANY_REQUESTS, Some("rate_limited")),
        "{body}"
    );
    assert!(cam.seen.lock().unwrap().describes.is_empty());
}

#[tokio::test]
async fn a_login_onvif_refuses_stops_everything() {
    let cam = fake_camera(&[("/stream1", H264), ("/stream2", H264)], false).await;
    let h = hub(Some(FakeOnvif {
        answers: true,
        refuse: true,
        ..Default::default()
    }))
    .await;
    let (status, body) = h.add(login("tapo", cam.port)).await;
    assert_eq!(
        (status, body["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("camera_auth_failed"))
    );
    assert!(cam.seen.lock().unwrap().describes.is_empty(), "no second try over RTSP");
}

#[tokio::test]
async fn onvif_links_with_a_login_inside_are_never_kept() {
    // Some cameras hand ONVIF clients links with their password in them.
    let cam = fake_camera(&[("/stream1", H264), ("/stream2", H264)], false).await;
    let onvif = FakeOnvif {
        answers: true,
        main_url: Some(format!(
            "rtsp://127.0.0.1:{}/user={USER}&password={PASS}&channel=1&stream=0.sdp",
            cam.port
        )),
        ..Default::default()
    };
    let connects = Arc::clone(&onvif.connects);
    let h = hub(Some(onvif)).await;
    let (status, body) = h.add(login("tapo", cam.port)).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(*connects.lock().unwrap(), 1);
    assert_eq!(body["brand"], "rtsp", "the preset's own links instead");
    assert!(!h.stored().contains(PASS));
}

#[tokio::test]
async fn a_xiongmai_camera_goes_to_the_dvrip_driver_when_its_port_answers() {
    let path = "/user={user}&password={pass}&channel=1&stream=0.sdp?real_stream";
    let cam = fake_camera(&[(path, H264)], true).await;
    let xm = FakeOnvif {
        answers: true,
        brand: Some("xiongmai"),
        ..Default::default()
    };
    let channels = Arc::clone(&xm.channels);
    let h = hub(Some(xm)).await;
    let mut req = login("xiongmai", cam.port);
    req["channel"] = json!(1);
    let (status, body) = h.add(req.clone()).await;
    assert_eq!((status, body["brand"].as_str()), (StatusCode::CREATED, Some("xiongmai")), "{body}");
    assert_eq!(channels.lock().unwrap().as_slice(), [json!(0)], "the preset's 1 is the driver's 0");
    assert!(cam.seen.lock().unwrap().describes.is_empty(), "no RTSP login: DVRIP added it");
    let (status, body) = h.add(req).await;
    assert_eq!(
        (status, body["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("already_added"))
    );
}

#[tokio::test]
async fn a_xiongmai_login_in_the_path_stays_out_of_what_is_stored() {
    let path = "/user={user}&password={pass}&channel=1&stream=0.sdp?real_stream";
    let cam = fake_camera(
        &[
            (path, H264),
            ("/user={user}&password={pass}&channel=1&stream=1.sdp?real_stream", H264),
        ],
        true,
    )
    .await;
    let h = hub(None).await;
    let mut req = login("xiongmai", cam.port);
    req["channel"] = json!(1);
    let (status, body) = h.add(req).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["brand"], "rtsp", "the preset's own links, with placeholders");
    let stored = h.stored();
    assert!(!stored.contains(PASS), "the password is never in a stored link: {stored}");
    assert!(stored.contains("user={user}&password={pass}"), "{stored}");
    assert!(!body.to_string().contains(PASS));
    // The live source gets the login filled in, for the RTSP client only.
    let id = body["id"].as_str().unwrap();
    let src = h.state.engine.source(&camstead_media::SourceKey::new(id, StreamId::Sub)).unwrap();
    assert!(src.url().contains(&format!("user={USER}&password={PASS}")));
}

#[tokio::test]
async fn a_pasted_link_with_a_login_is_split_into_its_fields() {
    let cam = fake_camera(&[("/live0", H264)], false).await;
    let h = hub(None).await;
    // eufy's app shows a link with a generated login in it.
    let (status, body) = h
        .add(json!({
            "preset": "eufy", "host": "", "username": "", "password": "",
            "mainUrl": format!("rtsp://{USER}:{PASS}@127.0.0.1:{}/live0", cam.port)
        }))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["host"], "127.0.0.1");
    let stored = h.stored();
    assert!(
        !stored.contains(PASS) && stored.contains(&format!("rtsp://127.0.0.1:{}/live0", cam.port)),
        "{stored}"
    );
    let record = h.state.store.cameras().unwrap().into_iter().next().unwrap();
    assert_eq!((record.username.as_str(), record.password.as_str()), (USER, PASS));
    // Any RTSP camera's link too, without a preset.
    let other = fake_camera(&[("/h264/ch1/main/av_stream", H264)], false).await;
    let (status, body) = h
        .add(json!({
            "brand": "rtsp", "host": "", "username": "admin", "password": "",
            "mainUrl": format!("rtsp://{USER}:{}@127.0.0.1:{}/h264/ch1/main/av_stream", PASS.replace('-', "%2D"), other.port)
        }))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert!(!h.stored().contains(PASS));
    // An RTSPS link is tried (ADR 0055; tests/rtsps.rs): nothing answers here.
    let (_, body) = h
        .add(json!({ "brand": "rtsp", "host": "", "username": "a", "password": "b", "mainUrl": "rtsps://127.0.0.1:9/x" }))
        .await;
    assert_eq!(body["error"]["code"], "camera_offline", "{body}");
}

#[tokio::test]
async fn foscam_finds_the_port_its_rtsp_is_on() {
    // The preset says 88, then 554; this "camera" answers neither, so the
    // address with a port is how a test reaches it: the port given wins.
    let cam = fake_camera(&[("/videoMain", H264), ("/videoSub", H264)], false).await;
    let h = hub(None).await;
    let (status, body) = h.add(login("foscam", cam.port)).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
}

#[tokio::test]
async fn a_foscam_camera_gets_pictures_from_its_preset_address() {
    // Foscam's picture is on the RTSP port over HTTP, its login in the query.
    let cam = fake_camera(&[("/videoMain", H264), ("/videoSub", H264)], false).await;
    cam.seen.lock().unwrap().gives_pictures = true;
    let h = hub(None).await;
    let (status, body) = h.add(login("foscam", cam.port)).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["brand"], "rtsp");
    assert_eq!(body["capabilities"]["snapshot"], true, "{body}");
    let id = body["id"].as_str().unwrap().to_string();
    let jpeg = h.state.cameras.snapshot(&id, StreamId::Sub).await.unwrap();
    assert_eq!(jpeg.as_ref(), JPEG);
    let seen = cam.seen.lock().unwrap();
    assert_eq!(seen.refused, 0);
    assert_eq!(seen.pictures.len(), 2, "one at setup, one now: {:?}", seen.pictures);
    assert!(seen.pictures[0].starts_with("/cgi-bin/CGIProxy.fcgi?cmd=snapPicture2&usr=admin&pwd="));
    drop(seen);
    // Kept with the login as placeholders only.
    let stored = h.stored();
    assert!(stored.contains("\"snapshotUrl\":"), "{stored}");
    assert!(stored.contains("usr={user}&pwd={pass}"), "{stored}");
    assert!(!stored.contains(PASS));
}

#[tokio::test]
async fn a_preset_address_without_a_picture_is_left_out() {
    let cam = fake_camera(&[("/videoMain", H264), ("/videoSub", H264)], false).await;
    let h = hub(None).await;
    let (status, body) = h.add(login("foscam", cam.port)).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    // The driver has no picture; the hub's come from the video's
    // keyframes instead (ADR 0106, tests/pictures.rs).
    assert!(h.stored().contains("\"snapshot\":false"), "{}", h.stored());
    assert_eq!(body["capabilities"]["snapshot"], true, "{body}");
    assert_eq!(cam.seen.lock().unwrap().pictures.len(), 1, "asked once, at setup");
    assert!(!h.stored().contains("snapshotUrl"));
    // This fake sends no video: no picture comes, and the address isn't
    // asked again.
    let id = body["id"].as_str().unwrap().to_string();
    let shot = tokio::time::timeout(std::time::Duration::from_millis(500), h.state.cameras.snapshot(&id, StreamId::Sub)).await;
    assert!(!matches!(shot, Ok(Ok(_))));
    assert_eq!(cam.seen.lock().unwrap().pictures.len(), 1, "never asked again");
}

#[tokio::test]
async fn try_onvif_passes_the_presets_picture_address() {
    let onvif = FakeOnvif {
        answers: true,
        ..Default::default()
    };
    let seen = Arc::clone(&onvif.snapshots);
    let h = hub(Some(onvif)).await;
    let (status, _) = h.add(login("hanwha", 8888)).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(
        seen.lock().unwrap().as_slice(),
        [json!("http://127.0.0.1/stw-cgi/video.cgi?msubmenu=snapshot&action=view")]
    );
}
