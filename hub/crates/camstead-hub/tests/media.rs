//! The camera's card, sounds and picture end to end (2026-10-17;
//! `contracts/hub-api.md` → "The camera's card", "Sounds", "After an
//! encoder change"): the API with a fake camera. The format is only ever
//! tested against fakes.

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use camstead_core::api::*;
use camstead_core::card::{CameraCard, CardPatch, CardState, FormatRequest};
use camstead_core::clock::{Clock, SystemClock};
use camstead_core::detection::Level;
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, DriverInfo, StreamSource};
use camstead_core::settings::{CameraSetting, CameraSettings, SettingKind, SettingPatch};
use camstead_core::sounds::{CameraSounds, Chime, SoundsPatch, Volume, VolumeKind};
use camstead_hub::net::Interfaces;
use camstead_hub::state::AppState;
use camstead_hub::{HubOptions, api};
use futures::StreamExt;
use futures::stream::BoxStream;
use serde_json::{Value, json};
use tokio::sync::broadcast;
use tower::ServiceExt;

/// A camera without a card or sounds of its own.
const PLAIN_HOST: &str = "192.168.1.60";

#[derive(Default)]
struct Cam {
    card: Option<CameraCard>,
    formats: u32,
    sounds: Option<CameraSounds>,
    sound_writes: Vec<SoundsPatch>,
    resolution: String,
    refreshes: u32,
    encoder_reads: u32,
}

type Shared = Arc<Mutex<Cam>>;

fn card() -> CameraCard {
    CameraCard {
        revision: String::new(),
        state: CardState::Ready,
        capacity_mib: Some(30_436),
        free_mib: Some(1_024),
        overwrite: Some(true),
        streams: vec![StreamId::Main, StreamId::Sub],
    }
    .sealed()
}

fn sounds() -> CameraSounds {
    CameraSounds {
        revision: String::new(),
        volumes: vec![Volume {
            kind: VolumeKind::Speaker,
            value: 90,
            min: 0,
            max: 100,
        }],
        doorbell_button: None,
        tunes: vec![],
        chimes: vec![Chime {
            id: 3,
            name: "Hall".into(),
            online: true,
            volume: Some(Level { value: 3, min: 0, max: 4 }),
            led: Some(true),
            tunes: vec![],
        }],
    }
    .sealed()
}

fn size_of(resolution: &str) -> (u32, u32) {
    let (w, h) = resolution.split_once('*').unwrap();
    (w.parse().unwrap(), h.parse().unwrap())
}

fn info(host: &str, resolution: &str) -> DriverInfo {
    let own = host != PLAIN_HOST;
    let (width, height) = size_of(resolution);
    DriverInfo {
        name: if own { "Porch".into() } else { "Garage".into() },
        model: Some("Fake 1".into()),
        firmware: None,
        serial: None,
        capabilities: Capabilities {
            snapshot: true,
            detections: vec![Detection::Motion],
            card: own,
            sounds: own,
            ..Capabilities::default()
        },
        streams: vec![
            StreamInfo {
                id: StreamId::Main,
                codec: "h264".into(),
                width,
                height,
                fps: 20,
                bitrate_kbps: 3072,
            },
            StreamInfo {
                id: StreamId::Sub,
                codec: "h264".into(),
                width: 896,
                height: 512,
                fps: 10,
                bitrate_kbps: 1024,
            },
        ],
        channel: None,
        extra: json!({}),
        factory_login: false,
    }
}

struct FakeCamera {
    host: String,
    events: broadcast::Sender<DriverEvent>,
    cam: Shared,
}

impl FakeCamera {
    fn display(&self) -> CameraSettings {
        let resolution = self.cam.lock().unwrap().resolution.clone();
        CameraSettings {
            section: "display".into(),
            fields: vec![CameraSetting {
                id: "hdResolution".into(),
                kind: SettingKind::Choice,
                value: json!(resolution),
                writable: true,
                options: vec![json!("2880*1616"), json!("2560*1440")],
                min: None,
                max: None,
                max_length: None,
            }],
        }
    }
}

#[async_trait]
impl CameraDriver for FakeCamera {
    fn host(&self) -> &str {
        &self.host
    }
    fn stream_source(&self, stream: StreamId) -> StreamSource {
        StreamSource {
            url: format!("rtsp://127.0.0.1:9/{}", stream.as_str()),
            username: "u".into(),
            password: "p".into(),
        }
    }
    async fn snapshot(&self, _stream: StreamId) -> Result<bytes::Bytes, DriverError> {
        Err(DriverError::Unsupported("snapshot".into()))
    }
    async fn ptz(&self, _req: &PtzRequest) -> Result<(), DriverError> {
        Ok(())
    }
    async fn siren(&self, _on: bool, _duration: Option<u32>) -> Result<(), DriverError> {
        panic!("a sound was played");
    }
    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        let rx = self.events.subscribe();
        Ok(futures::stream::unfold(rx, |mut rx| async move { rx.recv().await.ok().map(|e| (e, rx)) }).boxed())
    }
    async fn close(&self) {}

    async fn refresh_info(&self) -> Result<Option<DriverInfo>, DriverError> {
        let mut cam = self.cam.lock().unwrap();
        cam.refreshes += 1;
        Ok(Some(info(&self.host, &cam.resolution)))
    }
    /// What GetEnc alone gives: no codec of its own.
    async fn encoder_streams(&self) -> Result<Option<Vec<StreamInfo>>, DriverError> {
        let mut cam = self.cam.lock().unwrap();
        cam.encoder_reads += 1;
        let mut streams = info(&self.host, &cam.resolution).streams;
        for s in &mut streams {
            s.codec = "unknown".into();
        }
        Ok(Some(streams))
    }
    async fn settings(&self, section: &str) -> Result<CameraSettings, DriverError> {
        match section {
            "display" => Ok(self.display()),
            _ => Err(DriverError::Unsupported("section".into())),
        }
    }
    async fn set_setting(&self, section: &str, patch: &SettingPatch) -> Result<CameraSettings, DriverError> {
        let current = self.settings(section).await?;
        let field = current
            .fields
            .iter()
            .find(|f| f.id == patch.field)
            .ok_or(DriverError::InvalidSetting("field".into()))?;
        if field.value != patch.expected {
            return Err(DriverError::SettingChanged);
        }
        if !field.accepts(&patch.value) {
            return Err(DriverError::InvalidSetting("range".into()));
        }
        self.cam.lock().unwrap().resolution = patch.value.as_str().unwrap().to_string();
        Ok(self.display())
    }

    async fn camera_card(&self) -> Result<CameraCard, DriverError> {
        self.cam.lock().unwrap().card.clone().ok_or(DriverError::Unsupported("card".into()))
    }
    async fn set_camera_card(&self, patch: &CardPatch) -> Result<CameraCard, DriverError> {
        let mut cam = self.cam.lock().unwrap();
        let current = cam.card.clone().ok_or(DriverError::Unsupported("card".into()))?;
        current.check(patch)?;
        let after = CameraCard {
            overwrite: patch.overwrite.or(current.overwrite),
            ..current
        }
        .sealed();
        cam.card = Some(after.clone());
        Ok(after)
    }
    async fn format_card(&self, req: &FormatRequest) -> Result<CameraCard, DriverError> {
        let mut cam = self.cam.lock().unwrap();
        let current = cam.card.clone().ok_or(DriverError::Unsupported("card".into()))?;
        current.check_format(req)?;
        cam.formats += 1;
        let after = CameraCard {
            state: CardState::Ready,
            free_mib: current.capacity_mib,
            ..current
        }
        .sealed();
        cam.card = Some(after.clone());
        Ok(after)
    }
    async fn sounds(&self) -> Result<CameraSounds, DriverError> {
        self.cam
            .lock()
            .unwrap()
            .sounds
            .clone()
            .ok_or(DriverError::Unsupported("sounds".into()))
    }
    async fn set_sounds(&self, patch: &SoundsPatch) -> Result<CameraSounds, DriverError> {
        let mut cam = self.cam.lock().unwrap();
        let mut current = cam.sounds.clone().ok_or(DriverError::Unsupported("sounds".into()))?;
        current.check(patch)?;
        for (kind, value) in patch.volumes.iter().flatten() {
            if let Some(v) = current.volumes.iter_mut().find(|v| v.kind == *kind) {
                v.value = *value;
            }
        }
        let after = current.sealed();
        cam.sounds = Some(after.clone());
        cam.sound_writes.push(patch.clone());
        Ok(after)
    }
}

struct FakeFactory {
    events: broadcast::Sender<DriverEvent>,
    cam: Shared,
}

#[async_trait]
impl DriverFactory for FakeFactory {
    fn brand(&self) -> &'static str {
        "fake"
    }
    async fn connect(&self, req: &ConnectRequest) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
        let resolution = self.cam.lock().unwrap().resolution.clone();
        Ok((self.restore(&req.host, "", "", &json!({}))?, info(&req.host, &resolution)))
    }
    fn restore(&self, host: &str, _u: &str, _p: &str, _x: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        Ok(Arc::new(FakeCamera {
            host: host.into(),
            events: self.events.clone(),
            cam: Arc::clone(&self.cam),
        }))
    }
}

struct Harness {
    state: AppState,
    app: Router,
    cam: Shared,
    dir: std::path::PathBuf,
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

async fn harness() -> Harness {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let dir = std::env::temp_dir().join(format!("camstead-media-test-{}", camstead_core::ids::new_id()));
    let (events, _) = broadcast::channel(16);
    let cam = Arc::new(Mutex::new(Cam {
        card: Some(card()),
        sounds: Some(sounds()),
        resolution: "2880*1616".into(),
        ..Cam::default()
    }));
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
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
        clock,
        factories: vec![Arc::new(FakeFactory {
            events,
            cam: Arc::clone(&cam),
        })],
        notifier: Arc::new(|_: &Camera, _: &Event| {}) as camstead_hub::cameras::Notifier,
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
    Harness { state, app, cam, dir }
}

impl Harness {
    async fn call(&self, method: Method, path: &str, token: Option<&str>, body: Option<Value>) -> (StatusCode, Value) {
        let mut req = Request::builder().method(method).uri(path);
        if let Some(t) = token {
            req = req.header("authorization", format!("Bearer {t}"));
        }
        let req = match body {
            Some(b) => req
                .header("content-type", "application/json")
                .body(Body::from(b.to_string()))
                .unwrap(),
            None => req.body(Body::empty()).unwrap(),
        };
        let resp = self.app.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap().to_vec();
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    async fn pair_code(&self, code: &str, name: &str) -> String {
        let (status, body) = self
            .call(
                Method::POST,
                "/v1/pair",
                None,
                Some(json!({ "code": code, "deviceName": name, "platform": "android" })),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body["token"].as_str().unwrap().into()
    }

    async fn owner(&self) -> String {
        let link = api::next_pairing_code(&self.state).unwrap().uri;
        self.pair_code(&code_of(&link), "Owner").await
    }

    async fn invite(&self, by: &str, role: &str) -> String {
        let (status, link) = self
            .call(Method::POST, "/v1/invites", Some(by), Some(json!({ "role": role })))
            .await;
        assert_eq!(status, StatusCode::OK, "{link}");
        self.pair_code(&code_of(link["uri"].as_str().unwrap()), role).await
    }

    async fn add_camera(&self, token: &str, host: &str) -> String {
        let (status, cam) = self
            .call(
                Method::POST,
                "/v1/cameras",
                Some(token),
                Some(json!({ "host": host, "username": "admin", "password": "pw" })),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{cam}");
        cam["id"].as_str().unwrap().into()
    }

    async fn audit_actions(&self, token: &str) -> Vec<String> {
        let (_, page) = self.call(Method::GET, "/v1/audit", Some(token), None).await;
        page["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| format!("{}:{}", e["action"].as_str().unwrap_or(""), e["detail"].as_str().unwrap_or("")))
            .collect()
    }
}

fn code_of(uri: &str) -> String {
    uri.split("&c=").nth(1).unwrap().split('&').next().unwrap().to_string()
}

#[tokio::test]
async fn the_card_is_read_by_managers_and_formatted_only_by_the_owner() {
    let h = harness().await;
    let owner = h.owner().await;
    let admin = h.invite(&owner, "admin").await;
    let member = h.invite(&owner, "member").await;
    let cam = h.add_camera(&owner, "192.168.1.50").await;
    let garage = h.add_camera(&owner, PLAIN_HOST).await;
    let path = format!("/v1/cameras/{cam}/card");

    let (status, card) = h.call(Method::GET, &path, Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK, "{card}");
    assert_eq!(card["state"], "ready");
    assert_eq!(card["streams"], json!(["main", "sub"]));
    assert_eq!(h.call(Method::GET, &path, Some(&member), None).await.0, StatusCode::FORBIDDEN);
    let (status, err) = h.call(Method::GET, &format!("/v1/cameras/{garage}/card"), Some(&owner), None).await;
    assert_eq!((status, err["error"]["code"].clone()), (StatusCode::CONFLICT, json!("unsupported")));

    // Admins change the settings…
    let revision = card["revision"].as_str().unwrap().to_string();
    let (status, off) = h
        .call(
            Method::PUT,
            &path,
            Some(&admin),
            Some(json!({ "revision": revision, "overwrite": false })),
        )
        .await;
    assert_eq!((status, off["overwrite"].clone()), (StatusCode::OK, json!(false)), "{off}");
    let revision = off["revision"].as_str().unwrap().to_string();

    // …but only the owner formats, with the card they saw.
    let format = format!("{path}/format");
    let req = json!({ "revision": revision });
    assert_eq!(
        h.call(Method::POST, &format, Some(&admin), Some(req.clone())).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        h.call(Method::POST, &format, Some(&member), Some(req.clone())).await.0,
        StatusCode::FORBIDDEN
    );
    let (status, stale) = h
        .call(Method::POST, &format, Some(&owner), Some(json!({ "revision": "0000000000000000" })))
        .await;
    assert_eq!(
        (status, stale["error"]["code"].clone()),
        (StatusCode::CONFLICT, json!("setting_changed"))
    );
    assert_eq!(h.cam.lock().unwrap().formats, 0);
    // Nothing but the revision is taken.
    let (status, _) = h
        .call(
            Method::POST,
            &format,
            Some(&owner),
            Some(json!({ "revision": revision, "force": true })),
        )
        .await;
    assert_eq!(status.as_u16() / 100, 4);
    let (status, formatted) = h.call(Method::POST, &format, Some(&owner), Some(req)).await;
    assert_eq!(status, StatusCode::OK, "{formatted}");
    assert_eq!(formatted["freeMib"], formatted["capacityMib"]);
    assert_eq!(h.cam.lock().unwrap().formats, 1);
    let actions = h.audit_actions(&owner).await;
    assert!(actions.contains(&"cardFormatted:".to_string()), "{actions:?}");
    assert!(actions.contains(&"cameraSettings:card".to_string()), "{actions:?}");
}

#[tokio::test]
async fn sounds_change_for_managers_without_a_sound() {
    let h = harness().await;
    let owner = h.owner().await;
    let admin = h.invite(&owner, "admin").await;
    let member = h.invite(&owner, "member").await;
    let cam = h.add_camera(&owner, "192.168.1.50").await;
    let path = format!("/v1/cameras/{cam}/sounds");
    let (status, sounds) = h.call(Method::GET, &path, Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK, "{sounds}");
    assert_eq!(sounds["volumes"][0]["kind"], "speaker");
    assert_eq!(h.call(Method::GET, &path, Some(&member), None).await.0, StatusCode::FORBIDDEN);
    let revision = sounds["revision"].as_str().unwrap().to_string();
    let (status, after) = h
        .call(
            Method::PUT,
            &path,
            Some(&admin),
            Some(json!({ "revision": revision, "volumes": { "speaker": 40 } })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{after}");
    assert_eq!(after["volumes"][0]["value"], 40);
    // Out of range, or a level it hasn't got: refused before the camera.
    let revision = after["revision"].as_str().unwrap().to_string();
    let (status, _) = h
        .call(
            Method::PUT,
            &path,
            Some(&owner),
            Some(json!({ "revision": revision, "volumes": { "speaker": 101 } })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = h
        .call(
            Method::PUT,
            &path,
            Some(&owner),
            Some(json!({ "revision": revision, "volumes": { "alarm": 10 } })),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        h.cam
            .lock()
            .unwrap()
            .sound_writes
            .iter()
            .map(|p| p.volumes.clone())
            .collect::<Vec<_>>(),
        vec![Some(BTreeMap::from([(VolumeKind::Speaker, 40)]))]
    );
    assert!(h.audit_actions(&owner).await.contains(&"cameraSettings:sounds".to_string()));
}

#[tokio::test]
async fn a_new_resolution_is_followed_by_the_camera_s_streams() {
    let h = harness().await;
    let owner = h.owner().await;
    let cam = h.add_camera(&owner, "192.168.1.50").await;
    let (_, before) = h.call(Method::GET, &format!("/v1/cameras/{cam}"), Some(&owner), None).await;
    assert_eq!(before["streams"][0]["width"], 2880);
    // The event loop's own read first (it reads the camera when it
    // subscribes), so the next one is the encoder change's.
    for _ in 0..200 {
        if h.cam.lock().unwrap().refreshes > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let refreshes = h.cam.lock().unwrap().refreshes;
    assert_eq!(refreshes, 1);
    let mut ws = h.state.ws.subscribe();
    let (status, display) = h
        .call(
            Method::PATCH,
            &format!("/v1/cameras/{cam}/settings/display"),
            Some(&owner),
            Some(json!({ "field": "hdResolution", "value": "2560*1440", "expected": "2880*1616" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{display}");
    // The camera is read again, stored and sent to the apps.
    let camera = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let Ok(WsMessage::Camera { camera }) = ws.recv().await
                && camera.id == cam
                && camera.streams.iter().any(|s| s.id == StreamId::Main && s.width == 2560)
            {
                return camera;
            }
        }
    })
    .await
    .expect("the camera's new streams on the WebSocket");
    assert_eq!(camera.streams.iter().find(|s| s.id == StreamId::Main).unwrap().height, 1440);
    // Its encoder alone was read again (one call), its codec kept.
    assert_eq!(h.cam.lock().unwrap().encoder_reads, 1);
    assert_eq!(h.cam.lock().unwrap().refreshes, refreshes, "not everything again");
    assert!(camera.streams.iter().all(|s| s.codec == "h264"));
    let (_, after) = h.call(Method::GET, &format!("/v1/cameras/{cam}"), Some(&owner), None).await;
    assert_eq!(
        (after["streams"][0]["width"].clone(), after["streams"][0]["height"].clone()),
        (json!(2560), json!(1440))
    );
}
