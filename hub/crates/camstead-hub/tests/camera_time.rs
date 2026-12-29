//! Camera time from the hub end to end (ADR 0043; `contracts/hub-api.md` →
//! "Camera time from the hub"), against fake cameras whose clocks run on
//! the hub's injected clock: a camera added, the hub's zone (New York,
//! Sydney, Kolkata) and its changes, a camera back online, the daily check,
//! clocks off and the zone write that leaves one off, zones a camera can't
//! follow, the switch, roles, and the camera's own Time page.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use camstead_core::admin::*;
use camstead_core::api::*;
use camstead_core::clock::{Clock, FakeClock};
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, DriverInfo, StreamSource};
use camstead_core::ptz::Bounds;
use camstead_hub::camera_time::Timing;
use camstead_hub::net::Interfaces;
use camstead_hub::state::AppState;
use camstead_hub::{HubOptions, api};
use chrono::{DateTime, NaiveDateTime, Utc};
use futures::StreamExt;
use futures::stream::BoxStream;
use serde_json::{Value, json};
use tokio::sync::broadcast;
use tower::ServiceExt;

const HUB_IP: Ipv4Addr = Ipv4Addr::new(10, 98, 0, 2);
const CAM: &str = "10.98.0.7";
const CAM2: &str = "10.98.0.8";

/// One fake camera: its time settings, and how far its own clock is off.
#[derive(Clone)]
struct Cam {
    time: CameraTime,
    /// The camera's clock minus the right time, seconds.
    clock_error: i64,
    /// Its `SetTime` reads the clock in the *new* zone (the opposite of the
    /// E1 Pro), so a zone change leaves the clock off by the difference.
    reads_clock_in_new_zone: bool,
    /// No time settings (an NVR's channel, a generic camera).
    no_time: bool,
    /// Off the network: events fail.
    down: bool,
}

struct Lan {
    cams: HashMap<String, Cam>,
    /// Every write, in order: (host, patch).
    writes: Vec<(String, CameraTimePatch)>,
    reads: u32,
    /// Ends a camera's event stream (it drops off).
    drops: broadcast::Sender<String>,
}

type Shared = Arc<Mutex<Lan>>;

fn at(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
}

/// The test E1 Pro after its reset: UTC-8, summer time off with a
/// March-to-October rule, Reolink's ranges.
fn reset_time() -> CameraTime {
    let m = |month, week| DstMoment {
        month,
        week,
        weekday: 0,
        hour: 2,
        minute: 0,
    };
    CameraTime {
        revision: String::new(),
        utc_offset_minutes: -480,
        offsets: Bounds { min: -720, max: 780 },
        dst: Some(Dst {
            enabled: false,
            offset_minutes: 60,
            start: m(3, 2),
            end: m(10, 5),
        }),
        dst_offsets: vec![60, 120],
        hour_format: Some(HourFormat::H24),
        date_format: Some(DateFormat::Dmy),
        date_formats: vec![DateFormat::Mdy, DateFormat::Ymd, DateFormat::Dmy],
        local_time: NaiveDateTime::default(),
        dst_now: Some(false),
        drift_seconds: None,
        ntp: Some(true),
        follows: None,
    }
    .sealed()
}

fn cam() -> Cam {
    Cam {
        time: reset_time(),
        clock_error: 0,
        reads_clock_in_new_zone: false,
        no_time: false,
        down: false,
    }
}

struct FakeCamera {
    host: String,
    lan: Shared,
    clock: Arc<FakeClock>,
    events: broadcast::Sender<DriverEvent>,
}

impl FakeCamera {
    fn with<T>(&self, f: impl FnOnce(&mut Cam, &mut Lan) -> Result<T, DriverError>) -> Result<T, DriverError> {
        let mut lan = self.lan.lock().unwrap();
        let mut c = lan
            .cams
            .get(&self.host)
            .cloned()
            .ok_or_else(|| DriverError::Offline("nothing there".into()))?;
        if c.down {
            return Err(DriverError::Offline("off the network".into()));
        }
        let out = f(&mut c, &mut lan);
        lan.cams.insert(self.host.clone(), c);
        out
    }

    /// What the camera's clock says now.
    fn shown(&self, c: &Cam) -> CameraTime {
        let now = self.clock.now();
        CameraTime {
            local_time: c.time.local_at(now) + chrono::Duration::seconds(c.clock_error),
            dst_now: Some(c.time.dst_at(now)),
            ..c.time.clone()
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
        Ok(())
    }
    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        self.with(|_, _| Ok(()))?;
        let rx = self.events.subscribe();
        let drops = self.lan.lock().unwrap().drops.subscribe();
        let host = self.host.clone();
        Ok(futures::stream::unfold((rx, drops, host), |(mut rx, mut drops, host)| async move {
            loop {
                tokio::select! {
                    e = rx.recv() => return e.ok().map(|e| (e, (rx, drops, host))),
                    d = drops.recv() => match d {
                        Ok(h) if h == host => return None,
                        Ok(_) => {}
                        Err(_) => return None,
                    },
                }
            }
        })
        .boxed())
    }
    async fn close(&self) {}

    async fn camera_time(&self) -> Result<CameraTime, DriverError> {
        self.with(|c, lan| {
            if c.no_time {
                return Err(DriverError::Unsupported("time".into()));
            }
            lan.reads += 1;
            Ok(self.shown(c))
        })
    }

    async fn set_camera_time(&self, patch: &CameraTimePatch, now: DateTime<Utc>) -> Result<CameraTime, DriverError> {
        self.with(|c, lan| {
            c.time.check(patch)?;
            lan.writes.push((self.host.clone(), patch.clone()));
            let before = c.time.clone();
            c.time = c.time.applied(patch);
            // The driver sends `now` as the old zone's local time (the E1
            // Pro reads it so). A camera that reads it in the new zone ends
            // up off by the change.
            c.clock_error = if c.reads_clock_in_new_zone {
                (before.local_at(now) - c.time.local_at(now)).num_seconds()
            } else {
                0
            };
            Ok(self.shown(c))
        })
    }
}

struct FakeFactory {
    lan: Shared,
    clock: Arc<FakeClock>,
    events: broadcast::Sender<DriverEvent>,
}

#[async_trait]
impl DriverFactory for FakeFactory {
    fn brand(&self) -> &'static str {
        "fake"
    }
    async fn connect(&self, req: &ConnectRequest) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
        let no_time = {
            let lan = self.lan.lock().unwrap();
            let c = lan.cams.get(&req.host).ok_or(DriverError::Offline("nothing there".into()))?;
            c.no_time
        };
        let info = DriverInfo {
            name: format!("Camera {}", req.host),
            model: Some("E1 Pro".into()),
            firmware: None,
            serial: Some(format!("SERIAL-{}", req.host)),
            capabilities: Capabilities {
                admin: AdminCaps {
                    time: !no_time,
                    ..AdminCaps::default()
                },
                ..Capabilities::default()
            },
            streams: vec![StreamInfo {
                id: StreamId::Sub,
                codec: "h264".into(),
                width: 640,
                height: 360,
                fps: 10,
                bitrate_kbps: 512,
            }],
            channel: None,
            extra: json!({}),
            factory_login: false,
        };
        Ok((self.restore(&req.host, &req.username, &req.password, &json!({}))?, info))
    }
    fn restore(&self, host: &str, _user: &str, _password: &str, _x: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        Ok(Arc::new(FakeCamera {
            host: host.into(),
            lan: Arc::clone(&self.lan),
            clock: Arc::clone(&self.clock),
            events: self.events.clone(),
        }))
    }
}

struct Harness {
    state: AppState,
    app: Router,
    lan: Shared,
    clock: Arc<FakeClock>,
    dir: std::path::PathBuf,
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

async fn harness(now: &str) -> Harness {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let dir = std::env::temp_dir().join(format!("camstead-camera-time-test-{}", camstead_core::ids::new_id()));
    let (events, _) = broadcast::channel(16);
    let (drops, _) = broadcast::channel(16);
    let lan = Arc::new(Mutex::new(Lan {
        cams: HashMap::from([(CAM.to_string(), cam())]),
        writes: vec![],
        reads: 0,
        drops,
    }));
    let clock = Arc::new(FakeClock::new(at(now)));
    let opts = HubOptions {
        data_dir: dir.clone(),
        interfaces: Interfaces {
            lan: vec![IpAddr::V4(HUB_IP)],
            ..Default::default()
        },
        watch_network: false,
        watch_disk: false,
        advertise: Vec::new(),
        api_port: 8443,
        udp_port: 0,
        clock: Arc::clone(&clock) as Arc<dyn Clock>,
        factories: vec![Arc::new(FakeFactory {
            lan: Arc::clone(&lan),
            clock: Arc::clone(&clock),
            events,
        })],
        notifier: Arc::new(|_: &Camera, _: &Event| {}),
        cloud_url: None,
        no_cloud: true,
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
    state.camera_time.set_timing(Timing {
        tick: Duration::from_millis(30),
        settle: chrono::Duration::seconds(20),
        spacing: chrono::Duration::minutes(5),
        retry: chrono::Duration::minutes(10),
        daily: chrono::Duration::days(1),
    });
    let app = api::router(state.clone());
    Harness {
        state,
        app,
        lan,
        clock,
        dir,
    }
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
        let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap();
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
                Some(json!({ "host": host, "username": "admin", "password": "pw-123456" })),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{cam}");
        let id = cam["id"].as_str().unwrap().to_string();
        let state = self.state.clone();
        let i = id.clone();
        eventually("the camera online", move || {
            state.cameras.get(&i).is_ok_and(|c| c.status == CameraStatus::Online)
        })
        .await;
        // The hub notes it online (its check is `settle` later).
        camstead_hub::camera_time::run_due(&self.state).await;
        id
    }

    async fn set_zone(&self, token: &str, zone: &str) {
        let (status, body) = self
            .call(Method::PUT, "/v1/hub/time", Some(token), Some(json!({ "timeZone": zone })))
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }

    fn lan<T>(&self, f: impl FnOnce(&mut Lan) -> T) -> T {
        f(&mut self.lan.lock().unwrap())
    }

    fn cam(&self, host: &str) -> Cam {
        self.lan(|l| l.cams[host].clone())
    }

    fn writes(&self) -> usize {
        self.lan(|l| l.writes.len())
    }

    /// Moves the hub's clock on and runs a pass now (the loop runs too).
    async fn advance(&self, by: chrono::Duration) {
        self.clock.advance(by);
        camstead_hub::camera_time::run_due(&self.state).await;
    }

    async fn state_of(&self, token: &str, id: &str) -> Value {
        let (status, t) = self.call(Method::GET, "/v1/hub/time", Some(token), None).await;
        assert_eq!(status, StatusCode::OK, "{t}");
        t["cameras"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["cameraId"] == id)
            .cloned()
            .unwrap_or(Value::Null)
    }

    /// Until the camera's last check says `state`.
    async fn wait_state(&self, token: &str, id: &str, state: &str) -> Value {
        for _ in 0..300 {
            camstead_hub::camera_time::run_due(&self.state).await;
            let s = self.state_of(token, id).await;
            if s["state"] == state {
                return s;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("{id} never reached {state}: {}", self.state_of(token, id).await);
    }
}

fn code_of(uri: &str) -> String {
    uri.split("&c=").nth(1).unwrap().split('&').next().unwrap().to_string()
}

/// Up to 40 s: a camera turns offline only after 15 s without it.
async fn eventually<F: Fn() -> bool>(what: &str, f: F) {
    for _ in 0..2000 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("timed out waiting for {what}");
}

fn dst_of(c: &Cam) -> (bool, u8, u8, u8, u8) {
    let d = c.time.dst.unwrap();
    (d.enabled, d.start.month, d.start.week, d.end.month, d.end.week)
}

// ------------------------------------------------------------------- tests

#[tokio::test]
async fn a_camera_added_gets_the_hubs_zone_once_it_settles() {
    let h = harness("2026-10-17T21:34:10Z").await;
    let owner = h.owner().await;
    h.set_zone(&owner, "America/New_York").await;
    let id = h.add_camera(&owner, CAM).await;
    // Online, but not checked before it settles (20 s on the hub's clock).
    camstead_hub::camera_time::run_due(&h.state).await;
    assert_eq!(h.writes(), 0);
    assert_eq!(h.state_of(&owner, &id).await["state"], "pending");
    h.advance(chrono::Duration::seconds(21)).await;
    let s = h.wait_state(&owner, &id, "inStep").await;
    // One write: New York's standard offset and the US rule, the clock with it.
    let c = h.cam(CAM);
    assert_eq!(c.time.utc_offset_minutes, -300);
    assert_eq!(dst_of(&c), (true, 3, 2, 11, 1));
    assert_eq!(c.clock_error, 0);
    assert_eq!(h.writes(), 1);
    assert_eq!(s["changedAt"], s["checkedAt"]);
    assert_eq!(s["nextCheckAt"], "2026-10-18T21:34:31.000Z");
    // The camera's Time page says it follows the hub.
    let (status, t) = h.call(Method::GET, &format!("/v1/cameras/{id}/time"), Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK, "{t}");
    assert_eq!(t["follows"], json!({ "timeZone": "America/New_York", "state": "inStep" }));
    assert_eq!(t["utcOffsetMinutes"], -300);
    assert_eq!(t["driftSeconds"], 0);
    // In the activity log, by "Hub time".
    let (_, log) = h.call(Method::GET, "/v1/audit", Some(&owner), None).await;
    let lines = log["entries"].as_array().unwrap();
    assert!(
        lines
            .iter()
            .any(|e| e["actor"] == "Hub time" && e["action"] == "cameraSettings" && e["detail"] == "timeZone")
    );
    assert!(
        lines
            .iter()
            .any(|e| e["action"] == "hubTimeChanged" && e["detail"] == "America/New_York")
    );
}

#[tokio::test]
async fn the_daily_check_reads_and_writes_only_what_changed() {
    let h = harness("2026-10-17T21:34:10Z").await;
    let owner = h.owner().await;
    h.set_zone(&owner, "America/New_York").await;
    let id = h.add_camera(&owner, CAM).await;
    h.advance(chrono::Duration::seconds(21)).await;
    h.wait_state(&owner, &id, "inStep").await;
    let reads = h.lan(|l| l.reads);
    // Nothing due before a day has passed.
    h.advance(chrono::Duration::hours(23)).await;
    assert_eq!(h.lan(|l| l.reads), reads);
    // A day on: read, in step, nothing written.
    h.advance(chrono::Duration::hours(1)).await;
    assert_eq!(h.lan(|l| l.reads), reads + 1);
    assert_eq!(h.writes(), 1);
    // Across New York's change back to standard time (2026-11-01 06:00
    // UTC) the camera switches by its own rule: still nothing to write.
    h.clock.set(at("2026-11-01T05:30:00Z"));
    h.advance(chrono::Duration::hours(1)).await;
    assert_eq!(h.writes(), 1);
    let c = h.cam(CAM);
    assert_eq!(c.time.offset_at(h.clock.now()), -300);
    // Someone set the camera's zone by hand on the camera: put back.
    h.lan(|l| {
        let c = l.cams.get_mut(CAM).unwrap();
        c.time = CameraTime {
            utc_offset_minutes: 60,
            ..c.time.clone()
        }
        .sealed();
    });
    h.advance(chrono::Duration::days(1)).await;
    assert_eq!(h.writes(), 2);
    assert_eq!(h.cam(CAM).time.utc_offset_minutes, -300);
}

#[tokio::test]
async fn sydney_and_kolkata_and_the_hubs_zone_changing() {
    let h = harness("2026-10-17T21:34:10Z").await;
    let owner = h.owner().await;
    h.set_zone(&owner, "Australia/Sydney").await;
    let id = h.add_camera(&owner, CAM).await;
    h.advance(chrono::Duration::seconds(21)).await;
    h.wait_state(&owner, &id, "inStep").await;
    let c = h.cam(CAM);
    assert_eq!(c.time.utc_offset_minutes, 600);
    // Summer from October to April, across the new year.
    assert_eq!(dst_of(&c), (true, 10, 1, 4, 1));
    assert_eq!(c.time.offset_at(h.clock.now()), 660);
    assert_eq!(c.time.offset_at(at("2027-01-15T00:00:00Z")), 660);
    assert_eq!(c.time.offset_at(at("2027-06-15T00:00:00Z")), 600);
    // The hub moves to Kolkata: every camera at once, no settle.
    h.set_zone(&owner, "Asia/Kolkata").await;
    let mut done = false;
    for _ in 0..200 {
        camstead_hub::camera_time::run_due(&h.state).await;
        if h.cam(CAM).time.utc_offset_minutes == 330 {
            done = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(done, "the camera never got Kolkata's offset");
    let c = h.cam(CAM);
    // No summer time: the camera's rule stays, switched off.
    assert_eq!(dst_of(&c), (false, 10, 1, 4, 1));
    assert_eq!(c.time.offset_at(at("2027-01-15T00:00:00Z")), 330);
    assert_eq!(c.clock_error, 0);
    // Home & Away's own zone setting is the same zone: changing it there
    // moves the cameras too.
    let (status, mut automation) = h.call(Method::GET, "/v1/mode/automation", Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(automation["timeZone"], "Asia/Kolkata");
    automation["timeZone"] = json!("Europe/Lisbon");
    let (status, _) = h.call(Method::PUT, "/v1/mode/automation", Some(&owner), Some(automation)).await;
    assert_eq!(status, StatusCode::OK);
    let mut done = false;
    for _ in 0..200 {
        camstead_hub::camera_time::run_due(&h.state).await;
        if h.cam(CAM).time.utc_offset_minutes == 0 {
            done = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(done, "the camera never got Lisbon's offset");
    assert!(dst_of(&h.cam(CAM)).0, "Lisbon has summer time");
}

#[tokio::test]
async fn a_zone_write_that_leaves_the_clock_off_is_followed_by_the_clock() {
    let h = harness("2026-10-17T21:34:10Z").await;
    let owner = h.owner().await;
    h.lan(|l| l.cams.get_mut(CAM).unwrap().reads_clock_in_new_zone = true);
    h.set_zone(&owner, "America/New_York").await;
    let id = h.add_camera(&owner, CAM).await;
    h.advance(chrono::Duration::seconds(21)).await;
    h.wait_state(&owner, &id, "inStep").await;
    // The zone write left it 4 hours off (UTC-8 standard vs UTC-4 summer);
    // the hub then set the clock alone, in the new zone.
    let writes = h.lan(|l| l.writes.clone());
    assert_eq!(writes.len(), 2, "{writes:?}");
    assert!(writes[0].1.utc_offset_minutes.is_some());
    assert_eq!(writes[1].1.utc_offset_minutes, None);
    assert_eq!(writes[1].1.dst, None);
    assert_eq!(h.cam(CAM).clock_error, 0);
    let (_, log) = h.call(Method::GET, "/v1/audit", Some(&owner), None).await;
    assert!(
        log["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["actor"] == "Hub time" && e["detail"] == "timeSync")
    );
}

#[tokio::test]
async fn a_clock_off_by_more_than_30_s_is_set_and_one_within_isnt() {
    let h = harness("2026-10-17T21:34:10Z").await;
    let owner = h.owner().await;
    h.set_zone(&owner, "America/Los_Angeles").await;
    // Its zone is right (UTC-8, but summer time off: written), clock 25 s fast.
    h.lan(|l| l.cams.get_mut(CAM).unwrap().clock_error = 25);
    let id = h.add_camera(&owner, CAM).await;
    h.advance(chrono::Duration::seconds(21)).await;
    h.wait_state(&owner, &id, "inStep").await;
    assert_eq!(h.writes(), 1, "the zone's summer time, with the clock");
    // Its clock drifts 45 s slow: the next daily check sets it, alone.
    h.lan(|l| l.cams.get_mut(CAM).unwrap().clock_error = -45);
    h.advance(chrono::Duration::days(1)).await;
    let writes = h.lan(|l| l.writes.clone());
    assert_eq!(writes.len(), 2);
    assert_eq!(writes[1].1.utc_offset_minutes, None);
    assert_eq!(h.cam(CAM).clock_error, 0);
    // 20 s off: within the tolerance, left to NTP.
    h.lan(|l| l.cams.get_mut(CAM).unwrap().clock_error = 20);
    h.advance(chrono::Duration::days(1)).await;
    assert_eq!(h.writes(), 2);
}

#[tokio::test]
async fn a_hub_that_doesnt_know_its_zone_keeps_only_the_clock() {
    let h = harness("2026-10-17T21:34:10Z").await;
    let owner = h.owner().await;
    h.lan(|l| l.cams.get_mut(CAM).unwrap().clock_error = 3600);
    let id = h.add_camera(&owner, CAM).await;
    let (_, t) = h.call(Method::GET, "/v1/hub/time", Some(&owner), None).await;
    assert!(t.get("timeZone").is_none(), "{t}");
    assert_eq!(t["syncCameras"], true);
    h.advance(chrono::Duration::seconds(21)).await;
    h.wait_state(&owner, &id, "noZone").await;
    // The zone stays UTC-8; only the clock was set.
    let c = h.cam(CAM);
    assert_eq!((c.time.utc_offset_minutes, c.clock_error), (-480, 0));
    assert_eq!(h.writes(), 1);
    // Nothing on the camera's page says it follows anything.
    let (_, page) = h.call(Method::GET, &format!("/v1/cameras/{id}/time"), Some(&owner), None).await;
    assert!(page.get("follows").is_none());
    // Choosing UTC here counts.
    h.set_zone(&owner, "UTC").await;
    let (_, t) = h.call(Method::GET, "/v1/hub/time", Some(&owner), None).await;
    assert_eq!(t["timeZone"], "UTC");
    let mut done = false;
    for _ in 0..200 {
        camstead_hub::camera_time::run_due(&h.state).await;
        if h.cam(CAM).time.utc_offset_minutes == 0 {
            done = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(done);
}

#[tokio::test]
async fn zones_a_camera_cant_follow_get_their_offset_now_and_a_write_at_the_change() {
    // Lord Howe: summer time of 30 minutes, which the camera can't take.
    let h = harness("2027-04-03T00:00:00Z").await;
    let owner = h.owner().await;
    h.set_zone(&owner, "Australia/Lord_Howe").await;
    let id = h.add_camera(&owner, CAM).await;
    h.advance(chrono::Duration::seconds(21)).await;
    let s = h.wait_state(&owner, &id, "nearest").await;
    assert_eq!(s["reason"], "dstStep");
    // Summer now: +11:00, summer time off.
    let c = h.cam(CAM);
    assert_eq!((c.time.utc_offset_minutes, c.time.dst.unwrap().enabled), (660, false));
    // It ends 2027-04-03 15:00 UTC: the next check is just after, not a day on.
    assert_eq!(s["nextCheckAt"], "2027-04-03T15:00:01.000Z");
    h.clock.set(at("2027-04-03T15:00:02Z"));
    camstead_hub::camera_time::run_due(&h.state).await;
    assert_eq!(h.cam(CAM).time.utc_offset_minutes, 630);
    let (_, page) = h.call(Method::GET, &format!("/v1/cameras/{id}/time"), Some(&owner), None).await;
    assert_eq!(
        page["follows"],
        json!({ "timeZone": "Australia/Lord_Howe", "state": "nearest", "reason": "dstStep" })
    );
}

#[tokio::test]
async fn a_camera_back_online_is_checked_again() {
    let h = harness("2026-10-17T21:34:10Z").await;
    let owner = h.owner().await;
    h.set_zone(&owner, "America/New_York").await;
    let id = h.add_camera(&owner, CAM).await;
    h.advance(chrono::Duration::seconds(21)).await;
    h.wait_state(&owner, &id, "inStep").await;
    // It drops off (a reboot), and comes back with its clock reset.
    h.lan(|l| {
        let c = l.cams.get_mut(CAM).unwrap();
        c.down = true;
        c.clock_error = -86_400;
        let _ = l.drops.send(CAM.to_string());
    });
    let state = h.state.clone();
    let i = id.clone();
    eventually("the camera offline", move || {
        state.cameras.get(&i).is_ok_and(|c| c.status == CameraStatus::Offline)
    })
    .await;
    camstead_hub::camera_time::run_due(&h.state).await;
    h.lan(|l| l.cams.get_mut(CAM).unwrap().down = false);
    let state = h.state.clone();
    let i = id.clone();
    eventually("the camera back", move || {
        state.cameras.get(&i).is_ok_and(|c| c.status == CameraStatus::Online)
    })
    .await;
    // Back: checked once it settles, and at most every 5 minutes.
    h.advance(chrono::Duration::seconds(5)).await;
    assert_eq!(h.cam(CAM).clock_error, -86_400);
    h.advance(chrono::Duration::minutes(5)).await;
    let mut fixed = false;
    for _ in 0..200 {
        camstead_hub::camera_time::run_due(&h.state).await;
        if h.cam(CAM).clock_error == 0 {
            fixed = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(fixed, "the camera's clock wasn't set after it came back");
}

#[tokio::test]
async fn the_switch_roles_and_cameras_without_time() {
    let h = harness("2026-10-17T21:34:10Z").await;
    h.lan(|l| l.cams.insert(CAM2.into(), Cam { no_time: true, ..cam() }));
    let owner = h.owner().await;
    let admin = h.invite(&owner, "admin").await;
    let member = h.invite(&owner, "member").await;
    h.set_zone(&owner, "America/New_York").await;
    let id = h.add_camera(&owner, CAM).await;
    let id2 = h.add_camera(&owner, CAM2).await;
    // Admins read, members don't; only the owner writes.
    assert_eq!(h.call(Method::GET, "/v1/hub/time", Some(&admin), None).await.0, StatusCode::OK);
    assert_eq!(
        h.call(Method::GET, "/v1/hub/time", Some(&member), None).await.0,
        StatusCode::FORBIDDEN
    );
    let off = json!({ "syncCameras": false });
    assert_eq!(
        h.call(Method::PUT, "/v1/hub/time", Some(&admin), Some(off.clone())).await.0,
        StatusCode::FORBIDDEN
    );
    let (status, bad) = h
        .call(
            Method::PUT,
            "/v1/hub/time",
            Some(&owner),
            Some(json!({ "timeZone": "Mars/Olympus" })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}");
    assert_eq!(
        h.call(Method::PUT, "/v1/hub/time", Some(&owner), Some(json!({ "zone": "UTC" })))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(h.state_of(&owner, &id2).await["state"], "unsupported");
    // While it follows, the camera's zone isn't edited by hand.
    let (_, t) = h.call(Method::GET, &format!("/v1/cameras/{id}/time"), Some(&owner), None).await;
    let rev = t["revision"].clone();
    let (status, err) = h
        .call(
            Method::PUT,
            &format!("/v1/cameras/{id}/time"),
            Some(&owner),
            Some(json!({ "revision": rev, "utcOffsetMinutes": 60 })),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{err}");
    assert_eq!(err["error"]["code"], "follows_hub");
    // Formats still change.
    let (status, t) = h
        .call(
            Method::PUT,
            &format!("/v1/cameras/{id}/time"),
            Some(&owner),
            Some(json!({ "revision": rev, "hourFormat": "12h" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{t}");
    // Off: nothing is checked, the camera keeps what it has, and its zone
    // is the owner's to set again.
    let (status, t) = h.call(Method::PUT, "/v1/hub/time", Some(&owner), Some(off)).await;
    assert_eq!(status, StatusCode::OK, "{t}");
    assert_eq!(t, json!({ "timeZone": "America/New_York", "syncCameras": false, "cameras": [] }));
    let writes = h.writes();
    h.advance(chrono::Duration::days(2)).await;
    assert_eq!(h.writes(), writes);
    let (_, t) = h.call(Method::GET, &format!("/v1/cameras/{id}/time"), Some(&owner), None).await;
    assert!(t.get("follows").is_none());
    let (status, _) = h
        .call(
            Method::PUT,
            &format!("/v1/cameras/{id}/time"),
            Some(&owner),
            Some(json!({ "revision": t["revision"], "utcOffsetMinutes": 60 })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    // Back on: every camera checked at once, its zone put back.
    let (status, _) = h
        .call(Method::PUT, "/v1/hub/time", Some(&owner), Some(json!({ "syncCameras": true })))
        .await;
    assert_eq!(status, StatusCode::OK);
    let mut back = false;
    for _ in 0..200 {
        camstead_hub::camera_time::run_due(&h.state).await;
        if h.cam(CAM).time.utc_offset_minutes == -300 {
            back = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(back);
    let (_, log) = h.call(Method::GET, "/v1/audit", Some(&owner), None).await;
    let details: Vec<&str> = log["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["action"] == "hubTimeChanged")
        .filter_map(|e| e["detail"].as_str())
        .collect();
    assert!(details.contains(&"off") && details.contains(&"on"), "{details:?}");
}

#[tokio::test]
async fn a_hub_with_an_unset_clock_leaves_cameras_clocks_alone() {
    let h = harness("1970-01-01T00:10:00Z").await;
    let owner = h.owner().await;
    let id = h.add_camera(&owner, CAM).await;
    h.lan(|l| l.cams.get_mut(CAM).unwrap().clock_error = -3600);
    h.advance(chrono::Duration::seconds(21)).await;
    h.wait_state(&owner, &id, "noZone").await;
    assert_eq!(h.writes(), 0);
}
