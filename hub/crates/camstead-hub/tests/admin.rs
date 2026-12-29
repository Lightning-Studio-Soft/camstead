//! Camera administration and advanced network end to end
//! (`contracts/hub-api.md` → "Camera administration", "Advanced network";
//! ADR 0041), against a fake home network of cameras. Everything that would
//! change the owner's real camera's admin password, address, ports,
//! firmware, or reset or restart it, is tested here only.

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
use camstead_core::network::*;
use camstead_core::ptz::Bounds;
use camstead_core::wifi::{CameraWifi, Link, WifiBand, WifiNetwork, WifiNetworks, WifiSignal};
use camstead_hub::net::Interfaces;
use camstead_hub::state::AppState;
use camstead_hub::{HubOptions, api};
use chrono::{DateTime, NaiveDate, Utc};
use futures::StreamExt;
use futures::stream::BoxStream;
use serde_json::{Value, json};
use tokio::sync::broadcast;
use tower::ServiceExt;

const JPEG: &[u8] = &[0xff, 0xd8, 0xff, 0xe0, 0, 0x10, b'J', b'F', b'I', b'F', 0xff, 0xd9];
/// The hub's own address on the fake home network (10.99.0.0/24).
const HUB_IP: Ipv4Addr = Ipv4Addr::new(10, 99, 0, 2);
const CAM: &str = "10.99.0.7";
const SERIAL: &str = "FAKE0001";

/// How the fake camera takes a new login password.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Secure {
    Works,
    /// It refuses it: nothing changes.
    Refuses,
    /// It says yes and keeps the old one.
    Ignores,
    /// It takes it, and the answer is lost.
    LosesAnswer,
    /// It takes it, then drops off the network.
    DropsOff,
}

#[derive(Clone)]
struct Cam {
    serial: String,
    password: String,
    users: Vec<CameraUser>,
    time: CameraTime,
    network: NetworkSettings,
    wifi: CameraWifi,
}

/// How the fake camera takes a new Wi-Fi network (ADR 0045).
#[derive(Clone, Copy, PartialEq, Debug)]
enum Join {
    /// It joins it: the router there gives it `dhcp_next`.
    Works,
    /// Its own test says it can't; nothing changes.
    TestFails,
    /// It takes it, and the answer is lost.
    LosesAnswer,
    /// It takes it and is never seen again.
    Vanishes,
    /// It says yes and stays where it was.
    Stays,
}

/// The fake home network: cameras by address, and what reached them.
struct Lan {
    cams: HashMap<String, Cam>,
    /// Where the router puts a camera that asks for an address.
    dhcp_next: String,
    secure: Secure,
    /// Fresh logins tried, by address.
    logins: Vec<String>,
    time_writes: Vec<(CameraTimePatch, DateTime<Utc>)>,
    firmware: Vec<(String, usize)>,
    checks: u32,
    restarts: u32,
    resets: u32,
    join: Join,
    /// What the cameras were asked to test and to join: (ssid, password).
    wifi_tests: Vec<(String, String)>,
    wifi_writes: Vec<(String, String)>,
    /// Cameras without Wi-Fi.
    no_wifi: bool,
}

type Shared = Arc<Mutex<Lan>>;

fn wifi(ssid: &str, link: Link) -> CameraWifi {
    CameraWifi {
        revision: String::new(),
        link: Some(link),
        ssid: ssid.into(),
        signal: (link == Link::Wifi).then_some(WifiSignal {
            bars: 3,
            raw: 3,
            dbm: Some(-61),
        }),
        band: (link == Link::Wifi).then_some(WifiBand::Ghz2_4),
        can_test: true,
        can_scan: true,
        change: None,
    }
    .sealed()
}

fn users_of(names: &[(&str, UserLevel)], login: &str) -> Vec<CameraUser> {
    names
        .iter()
        .map(|(n, level)| CameraUser {
            name: (*n).into(),
            level: *level,
            hub: *n == login,
        })
        .collect()
}

fn time() -> CameraTime {
    CameraTime {
        revision: String::new(),
        utc_offset_minutes: -480,
        offsets: Bounds { min: -720, max: 780 },
        dst: Some(Dst {
            enabled: false,
            offset_minutes: 60,
            start: DstMoment {
                month: 3,
                week: 2,
                weekday: 0,
                hour: 2,
                minute: 0,
            },
            end: DstMoment {
                month: 10,
                week: 5,
                weekday: 0,
                hour: 2,
                minute: 0,
            },
        }),
        dst_offsets: vec![60, 120],
        hour_format: Some(HourFormat::H24),
        date_format: Some(DateFormat::Dmy),
        date_formats: vec![DateFormat::Mdy, DateFormat::Ymd, DateFormat::Dmy],
        // Eight hours behind the hub's clock (now()), 30 s fast.
        local_time: NaiveDate::from_ymd_opt(2026, 7, 1).unwrap().and_hms_opt(8, 0, 30).unwrap(),
        dst_now: Some(false),
        drift_seconds: None,
        ntp: Some(true),
        follows: None,
    }
    .sealed()
}

fn service(kind: ServiceKind, enabled: bool, port: u16, needed: bool) -> NetworkService {
    NetworkService {
        kind,
        enabled,
        port,
        needed,
        always_on: kind == ServiceKind::Media,
    }
}

fn network(address: &str) -> NetworkSettings {
    NetworkSettings {
        revision: String::new(),
        mode: AddressMode::Dhcp,
        address: address.into(),
        mask: "255.255.255.0".into(),
        gateway: "10.99.0.1".into(),
        dns_auto: true,
        dns_primary: "10.99.0.1".into(),
        dns_secondary: String::new(),
        mac: Some("02:00:00:00:00:07".into()),
        link: Some("lan".into()),
        services: vec![
            service(ServiceKind::Http, false, 80, false),
            service(ServiceKind::Https, true, 443, true),
            service(ServiceKind::Rtsp, true, 554, true),
            service(ServiceKind::Onvif, false, 8000, false),
            service(ServiceKind::Media, true, 9000, true),
        ],
        upnp: Some(true),
        p2p: Some(true),
        moving: None,
    }
    .sealed()
}

fn cam(serial: &str, password: &str, address: &str) -> Cam {
    Cam {
        serial: serial.into(),
        password: password.into(),
        users: users_of(&[("admin", UserLevel::Admin), ("kid", UserLevel::Guest)], "admin"),
        time: time(),
        network: network(address),
        wifi: wifi("Home", Link::Wifi),
    }
}

fn now() -> DateTime<Utc> {
    DateTime::parse_from_rfc3339("2026-07-01T16:00:00Z").unwrap().with_timezone(&Utc)
}

struct FakeCamera {
    host: String,
    user: String,
    password: String,
    events: broadcast::Sender<DriverEvent>,
    lan: Shared,
}

impl FakeCamera {
    /// The camera at this driver's address, when the driver's login works there.
    fn at<T>(&self, f: impl FnOnce(&mut Cam, &mut Lan) -> Result<T, DriverError>) -> Result<T, DriverError> {
        let mut lan = self.lan.lock().unwrap();
        let mut cam = lan
            .cams
            .get(&self.host)
            .cloned()
            .ok_or_else(|| DriverError::Offline("nothing at that address".into()))?;
        if cam.password != self.password {
            return Err(DriverError::AuthFailed);
        }
        let out = f(&mut cam, &mut lan);
        if let Some(slot) = lan.cams.get_mut(&self.host) {
            *slot = cam;
        }
        out
    }

    fn users(&self, cam: &Cam) -> CameraUsers {
        CameraUsers {
            users: cam
                .users
                .iter()
                .map(|u| CameraUser {
                    hub: u.name == self.user,
                    ..u.clone()
                })
                .collect(),
            levels: vec![UserLevel::Admin, UserLevel::Guest],
            name_length: Bounds { min: 1, max: 31 },
            password_length: Bounds { min: 6, max: 31 },
            factory_password: false,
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
        Ok(bytes::Bytes::from_static(JPEG))
    }
    async fn ptz(&self, _req: &PtzRequest) -> Result<(), DriverError> {
        Ok(())
    }
    async fn siren(&self, _on: bool, _duration: Option<u32>) -> Result<(), DriverError> {
        Ok(())
    }
    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        self.at(|_, _| Ok(()))?;
        let rx = self.events.subscribe();
        Ok(futures::stream::unfold(rx, |mut rx| async move { rx.recv().await.ok().map(|e| (e, rx)) }).boxed())
    }
    async fn close(&self) {}

    async fn camera_users(&self) -> Result<CameraUsers, DriverError> {
        self.at(|c, _| Ok(self.users(c)))
    }
    async fn add_camera_user(&self, user: &NewCameraUser) -> Result<CameraUsers, DriverError> {
        self.at(|c, _| {
            c.users.push(CameraUser {
                name: user.name.clone(),
                level: user.level,
                hub: false,
            });
            Ok(self.users(c))
        })
    }
    async fn set_camera_user_password(&self, name: &str, _password: &str) -> Result<(), DriverError> {
        self.at(|c, _| {
            c.users
                .iter()
                .find(|u| u.name == name)
                .ok_or(DriverError::InvalidSetting("no user".into()))?;
            Ok(())
        })
    }
    async fn delete_camera_user(&self, name: &str) -> Result<CameraUsers, DriverError> {
        self.at(|c, _| {
            c.users.retain(|u| u.name != name);
            Ok(self.users(c))
        })
    }
    async fn change_login_password(&self, new: &str) -> Result<(), DriverError> {
        let host = self.host.clone();
        self.at(|c, lan| match lan.secure {
            Secure::Works => {
                c.password = new.into();
                Ok(())
            }
            Secure::Refuses => Err(DriverError::InvalidSetting("the camera refused it".into())),
            Secure::Ignores => Ok(()),
            Secure::LosesAnswer => {
                c.password = new.into();
                Err(DriverError::Offline("no answer".into()))
            }
            Secure::DropsOff => {
                c.password = new.into();
                lan.cams.remove(&host);
                Ok(())
            }
        })
    }
    async fn camera_time(&self) -> Result<CameraTime, DriverError> {
        self.at(|c, _| Ok(c.time.clone()))
    }
    async fn set_camera_time(&self, patch: &CameraTimePatch, now: DateTime<Utc>) -> Result<CameraTime, DriverError> {
        self.at(|c, lan| {
            c.time.check(patch)?;
            lan.time_writes.push((patch.clone(), now));
            let mut after = c.time.applied(patch);
            after.local_time = after.local_at(now);
            c.time = after.sealed();
            Ok(c.time.clone())
        })
    }
    async fn firmware(&self) -> Result<Firmware, DriverError> {
        self.at(|_, _| {
            Ok(Firmware {
                version: Some("v3.1.0.4417_2412122130".into()),
                build_date: Some("2412122130".into()),
                hardware: Some("IPC_NT1NA45MP".into()),
                model: Some("E1 Pro".into()),
                online_check: true,
                upload: true,
                file_types: vec!["pak".into(), "paks".into()],
                last_check: None,
                installing: None,
            })
        })
    }
    async fn check_firmware(&self) -> Result<(Option<bool>, Option<String>), DriverError> {
        self.at(|_, lan| {
            lan.checks += 1;
            Ok((Some(true), Some("v3.1.0.5000".into())))
        })
    }
    async fn install_firmware(&self, name: &str, file: bytes::Bytes) -> Result<(), DriverError> {
        self.at(|_, lan| {
            lan.firmware.push((name.into(), file.len()));
            Ok(())
        })
    }
    async fn restart(&self) -> Result<(), DriverError> {
        self.at(|_, lan| {
            lan.restarts += 1;
            Ok(())
        })
    }
    async fn factory_reset(&self) -> Result<(), DriverError> {
        self.at(|_, lan| {
            lan.resets += 1;
            Ok(())
        })
    }
    async fn network(&self) -> Result<NetworkSettings, DriverError> {
        self.at(|c, _| Ok(c.network.clone()))
    }
    async fn camera_wifi(&self) -> Result<CameraWifi, DriverError> {
        self.at(|c, _| Ok(c.wifi.clone()))
    }
    async fn scan_wifi(&self) -> Result<WifiNetworks, DriverError> {
        self.at(|_, _| {
            let n = |ssid: &str, bars, secured| WifiNetwork {
                ssid: ssid.into(),
                bars,
                secured,
            };
            Ok(WifiNetworks::from_seen([
                n("Home", 3, true),
                n("Home-5G", 4, true),
                n("Cafe", 1, false),
            ]))
        })
    }
    async fn test_wifi(&self, ssid: &str, password: &str) -> Result<bool, DriverError> {
        self.at(|_, lan| {
            lan.wifi_tests.push((ssid.into(), password.into()));
            Ok(lan.join != Join::TestFails)
        })
    }
    async fn set_camera_wifi(&self, ssid: &str, password: &str) -> Result<(), DriverError> {
        let host = self.host.clone();
        let mut lan = self.lan.lock().unwrap();
        let mut c = lan.cams.get(&host).cloned().ok_or(DriverError::Offline("gone".into()))?;
        if c.password != self.password {
            return Err(DriverError::AuthFailed);
        }
        lan.wifi_writes.push((ssid.into(), password.into()));
        if c.wifi.link == Some(Link::Lan) {
            // On its cable it keeps the network for later, where it is.
            c.wifi = CameraWifi {
                ssid: ssid.into(),
                ..c.wifi.clone()
            }
            .sealed();
            lan.cams.insert(host, c);
            return Ok(());
        }
        match lan.join {
            Join::Stays => Ok(()),
            Join::Vanishes => {
                lan.cams.remove(&host);
                Ok(())
            }
            Join::TestFails => Err(DriverError::InvalidSetting("the camera refused it".into())),
            Join::Works | Join::LosesAnswer => {
                c.wifi = wifi(ssid, Link::Wifi);
                let to = lan.dhcp_next.clone();
                c.network = NetworkSettings {
                    address: to.clone(),
                    ..c.network.clone()
                }
                .sealed();
                lan.cams.remove(&host);
                lan.cams.insert(to, c);
                if lan.join == Join::LosesAnswer {
                    Err(DriverError::Offline("no answer".into()))
                } else {
                    Ok(())
                }
            }
        }
    }
    async fn set_network(&self, current: &NetworkSettings, next: &NetworkSettings) -> Result<Option<NetworkSettings>, DriverError> {
        let host = self.host.clone();
        let mut lan = self.lan.lock().unwrap();
        let mut c = lan.cams.get(&host).cloned().ok_or(DriverError::Offline("gone".into()))?;
        if c.password != self.password {
            return Err(DriverError::AuthFailed);
        }
        if c.network.revision != current.revision {
            return Err(DriverError::SettingChanged);
        }
        let to = match current.address_change(next) {
            AddressChange::Same => None,
            AddressChange::To(ip) => Some(ip.to_string()),
            AddressChange::Unknown => Some(lan.dhcp_next.clone()),
        };
        c.network = NetworkSettings {
            address: to.clone().unwrap_or(c.network.address.clone()),
            moving: None,
            ..next.clone()
        }
        .sealed();
        match to {
            None => {
                lan.cams.insert(host, c.clone());
                Ok(Some(c.network))
            }
            Some(to) => {
                lan.cams.remove(&host);
                lan.cams.insert(to, c);
                Ok(None)
            }
        }
    }
}

struct FakeFactory {
    events: broadcast::Sender<DriverEvent>,
    lan: Shared,
}

#[async_trait]
impl DriverFactory for FakeFactory {
    fn brand(&self) -> &'static str {
        "fake"
    }
    async fn discover(&self, _lan: &[IpAddr]) -> Vec<camstead_core::driver::Discovered> {
        let mut hosts: Vec<String> = self.lan.lock().unwrap().cams.keys().cloned().collect();
        hosts.sort();
        hosts
            .into_iter()
            .map(|host| camstead_core::driver::Discovered {
                host,
                name: None,
                model: None,
                id: None,
                paired: None,
            })
            .collect()
    }
    async fn connect(&self, req: &ConnectRequest) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
        let (serial, no_wifi) = {
            let mut lan = self.lan.lock().unwrap();
            lan.logins.push(req.host.clone());
            let c = lan.cams.get(&req.host).ok_or(DriverError::Offline("nothing there".into()))?;
            if c.password != req.password {
                return Err(DriverError::AuthFailed);
            }
            (c.serial.clone(), lan.no_wifi)
        };
        let info = DriverInfo {
            name: "Front Door".into(),
            model: Some("E1 Pro".into()),
            firmware: Some("v3.1.0.4417_2412122130".into()),
            serial: Some(serial),
            capabilities: Capabilities {
                snapshot: true,
                detections: vec![Detection::Motion],
                admin: AdminCaps {
                    users: true,
                    time: true,
                    firmware: true,
                    restart: true,
                    factory_reset: true,
                    network: true,
                    wifi: !no_wifi,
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
            factory_login: req.password.is_empty(),
        };
        Ok((self.restore(&req.host, &req.username, &req.password, &json!({}))?, info))
    }
    fn restore(&self, host: &str, user: &str, password: &str, _x: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        Ok(Arc::new(FakeCamera {
            host: host.into(),
            user: user.into(),
            password: password.into(),
            events: self.events.clone(),
            lan: Arc::clone(&self.lan),
        }))
    }
}

struct Harness {
    state: AppState,
    app: Router,
    lan: Shared,
    dir: std::path::PathBuf,
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

async fn harness() -> Harness {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let dir = std::env::temp_dir().join(format!("camstead-admin-test-{}", camstead_core::ids::new_id()));
    let (events, _) = broadcast::channel(16);
    let lan = Arc::new(Mutex::new(Lan {
        cams: HashMap::from([(CAM.to_string(), cam(SERIAL, "", CAM))]),
        dhcp_next: "10.99.0.77".into(),
        secure: Secure::Works,
        logins: vec![],
        time_writes: vec![],
        firmware: vec![],
        checks: 0,
        restarts: 0,
        resets: 0,
        join: Join::Works,
        wifi_tests: vec![],
        wifi_writes: vec![],
        no_wifi: false,
    }));
    let clock: Arc<dyn Clock> = Arc::new(FakeClock::new(now()));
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
        clock,
        factories: vec![Arc::new(FakeFactory {
            events,
            lan: Arc::clone(&lan),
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
    state.admin.set_follow_timing(Duration::from_millis(600), Duration::from_millis(20));
    state.admin.set_wifi_settle(Duration::from_millis(20));
    let app = api::router(state.clone());
    Harness { state, app, lan, dir }
}

impl Harness {
    async fn call_raw(&self, req: Request<Body>) -> (StatusCode, Value, String) {
        let resp = self.app.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap().to_vec();
        let text = String::from_utf8_lossy(&bytes).to_string();
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null), text)
    }

    async fn call(&self, method: Method, path: &str, token: Option<&str>, body: Option<Value>) -> (StatusCode, Value, String) {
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
        self.call_raw(req).await
    }

    async fn pair_code(&self, code: &str, name: &str) -> String {
        let (status, body, _) = self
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
        let (status, link, _) = self
            .call(Method::POST, "/v1/invites", Some(by), Some(json!({ "role": role })))
            .await;
        assert_eq!(status, StatusCode::OK, "{link}");
        self.pair_code(&code_of(link["uri"].as_str().unwrap()), role).await
    }

    /// The camera added with the factory login (admin, no password).
    async fn add_camera(&self, token: &str) -> String {
        let (status, cam, _) = self
            .call(
                Method::POST,
                "/v1/cameras",
                Some(token),
                Some(json!({ "host": CAM, "username": "admin", "password": "" })),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{cam}");
        assert_eq!(cam["capabilities"]["admin"]["users"], true);
        let id = cam["id"].as_str().unwrap().to_string();
        let state = self.state.clone();
        let i = id.clone();
        eventually("the camera online", move || {
            state.cameras.get(&i).is_ok_and(|c| c.status == CameraStatus::Online)
        })
        .await;
        id
    }

    fn lan<T>(&self, f: impl FnOnce(&mut Lan) -> T) -> T {
        f(&mut self.lan.lock().unwrap())
    }

    fn stored_password(&self, id: &str) -> String {
        self.state.store.camera(id).unwrap().unwrap().password
    }
}

fn code_of(uri: &str) -> String {
    uri.split("&c=").nth(1).unwrap().split('&').next().unwrap().to_string()
}

async fn eventually<F: Fn() -> bool>(what: &str, f: F) {
    for _ in 0..300 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("timed out waiting for {what}");
}

// ------------------------------------------------------------------ users

#[tokio::test]
async fn users_are_read_by_managers_and_changed_by_the_owner_and_the_login_stays() {
    let h = harness().await;
    let owner = h.owner().await;
    let admin = h.invite(&owner, "admin").await;
    let member = h.invite(&owner, "member").await;
    let id = h.add_camera(&owner).await;
    let path = format!("/v1/cameras/{id}/users");

    let (status, users, _) = h.call(Method::GET, &path, Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK, "{users}");
    assert_eq!(users["factoryPassword"], true);
    assert_eq!(users["users"][0], json!({ "name": "admin", "level": "admin", "hub": true }));
    assert_eq!(users["passwordLength"], json!({ "min": 6, "max": 31 }));
    assert_eq!(h.call(Method::GET, &path, Some(&admin), None).await.0, StatusCode::OK);
    assert_eq!(h.call(Method::GET, &path, Some(&member), None).await.0, StatusCode::FORBIDDEN);

    // Adding: the owner only, checked first; nothing echoes a password.
    let new = json!({ "name": "family", "password": "s3cret-pw", "level": "guest" });
    assert_eq!(
        h.call(Method::POST, &path, Some(&admin), Some(new.clone())).await.0,
        StatusCode::FORBIDDEN
    );
    let (status, users, text) = h.call(Method::POST, &path, Some(&owner), Some(new.clone())).await;
    assert_eq!(status, StatusCode::CREATED, "{users}");
    assert!(!text.contains("s3cret"));
    assert!(users["users"].as_array().unwrap().iter().any(|u| u["name"] == "family"));
    let (status, err, _) = h.call(Method::POST, &path, Some(&owner), Some(new)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{err}");
    let short = json!({ "name": "other", "password": "abc", "level": "guest" });
    assert_eq!(
        h.call(Method::POST, &path, Some(&owner), Some(short)).await.0,
        StatusCode::BAD_REQUEST
    );

    // Another user's password; the hub's login only through Secure.
    let pw = json!({ "password": "an0ther-pw" });
    assert_eq!(
        h.call(Method::PUT, &format!("{path}/kid/password"), Some(&owner), Some(pw.clone()))
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    let (status, err, _) = h
        .call(Method::PUT, &format!("{path}/admin/password"), Some(&owner), Some(pw.clone()))
        .await;
    assert_eq!((status, err["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("hub_login")));
    assert_eq!(
        h.call(Method::PUT, &format!("{path}/nobody/password"), Some(&owner), Some(pw))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    // Never the hub's login deleted.
    let (status, err, _) = h.call(Method::DELETE, &format!("{path}/admin"), Some(&owner), None).await;
    assert_eq!((status, err["error"]["code"].as_str()), (StatusCode::CONFLICT, Some("hub_login")));
    assert_eq!(
        h.call(Method::DELETE, &format!("{path}/kid"), Some(&admin), None).await.0,
        StatusCode::FORBIDDEN
    );
    let (status, users, _) = h.call(Method::DELETE, &format!("{path}/kid"), Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK, "{users}");
    assert!(!users["users"].as_array().unwrap().iter().any(|u| u["name"] == "kid"));
    assert_eq!(h.lan(|l| l.cams[CAM].users.len()), 2);
}

// ------------------------------------------------------- secure this camera

#[tokio::test]
async fn secure_sets_a_strong_password_checks_it_and_keeps_it() {
    let h = harness().await;
    let owner = h.owner().await;
    let admin = h.invite(&owner, "admin").await;
    let id = h.add_camera(&owner).await;
    let path = format!("/v1/cameras/{id}/secure");
    assert_eq!(h.call(Method::POST, &path, Some(&admin), None).await.0, StatusCode::FORBIDDEN);

    let (status, users, text) = h.call(Method::POST, &path, Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK, "{users}");
    assert_eq!(users.get("factoryPassword"), None);
    let new = h.lan(|l| l.cams[CAM].password.clone());
    // 24 letters and digits from the hub's (injected) randomness, never in
    // a reply.
    assert_eq!(new.len(), STRONG_LENGTH);
    assert!(new.chars().all(|c| c.is_ascii_alphanumeric()));
    assert_eq!(new, strong_password(&camstead_core::random::FakeRandom::new(7), STRONG_LENGTH));
    assert!(!text.contains(&new));
    // Kept, nothing pending, and the camera runs with it.
    assert_eq!(h.stored_password(&id), new);
    assert_eq!(h.state.store.pending_password(&id).unwrap(), None);
    let (status, users, _) = h.call(Method::GET, &format!("/v1/cameras/{id}/users"), Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK, "{users}");
    assert_eq!(users.get("factoryPassword"), None);
    // The check was a fresh login with the new password.
    assert!(h.lan(|l| l.logins.iter().filter(|x| *x == CAM).count()) >= 2);
    let (_, audit, _) = h.call(Method::GET, "/v1/audit", Some(&owner), None).await;
    assert!(
        audit["entries"].as_array().unwrap().iter().any(|e| e["detail"] == "secured"),
        "{audit}"
    );
}

#[tokio::test]
async fn a_secure_that_fails_keeps_the_old_password() {
    for mode in [Secure::Refuses, Secure::Ignores] {
        let h = harness().await;
        let owner = h.owner().await;
        let id = h.add_camera(&owner).await;
        h.lan(|l| l.secure = mode);
        let (status, err, _) = h.call(Method::POST, &format!("/v1/cameras/{id}/secure"), Some(&owner), None).await;
        assert!(status.is_client_error(), "{mode:?}: {status} {err}");
        assert_eq!(h.stored_password(&id), "", "{mode:?}");
        assert_eq!(h.state.store.pending_password(&id).unwrap(), None, "{mode:?}");
        assert_eq!(h.lan(|l| l.cams[CAM].password.clone()), "", "{mode:?}");
        // The camera still works with its old login.
        let (status, _, _) = h.call(Method::GET, &format!("/v1/cameras/{id}/users"), Some(&owner), None).await;
        assert_eq!(status, StatusCode::OK, "{mode:?}");
    }
}

#[tokio::test]
async fn a_lost_answer_is_settled_by_which_password_works() {
    // The camera took it and the answer was lost: the new one works, so it's kept.
    let h = harness().await;
    let owner = h.owner().await;
    let id = h.add_camera(&owner).await;
    h.lan(|l| l.secure = Secure::LosesAnswer);
    let (status, err, _) = h.call(Method::POST, &format!("/v1/cameras/{id}/secure"), Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK, "{err}");
    let new = h.lan(|l| l.cams[CAM].password.clone());
    assert!(!new.is_empty());
    assert_eq!(h.stored_password(&id), new);

    // It took it and dropped off: neither works, both are kept until it
    // answers again, then the one that works is kept.
    let h = harness().await;
    let owner = h.owner().await;
    let id = h.add_camera(&owner).await;
    h.lan(|l| l.secure = Secure::DropsOff);
    let (status, err, _) = h.call(Method::POST, &format!("/v1/cameras/{id}/secure"), Some(&owner), None).await;
    assert_eq!(
        (status, err["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("camera_offline"))
    );
    let pending = h.state.store.pending_password(&id).unwrap().expect("kept beside the old one");
    assert_eq!(h.stored_password(&id), "");
    // It comes back (with the new password); the hub settles it.
    h.lan(|l| {
        let mut c = cam(SERIAL, &pending, CAM);
        c.password = pending.clone();
        l.cams.insert(CAM.into(), c);
    });
    camstead_hub::admin::resume(&h.state);
    let (state, i) = (h.state.clone(), id.clone());
    eventually("the new password kept", move || {
        state.store.pending_password(&i).unwrap().is_none() && state.store.camera(&i).unwrap().unwrap().password == pending
    })
    .await;
}

// ------------------------------------------------------------------- time

#[tokio::test]
async fn time_shows_its_drift_and_is_set_from_the_hubs_clock() {
    let h = harness().await;
    let owner = h.owner().await;
    let admin = h.invite(&owner, "admin").await;
    let id = h.add_camera(&owner).await;
    let path = format!("/v1/cameras/{id}/time");
    let (status, t, _) = h.call(Method::GET, &path, Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK, "{t}");
    assert_eq!(t["utcOffsetMinutes"], -480);
    assert_eq!(t["driftSeconds"], 30);
    assert_eq!(t["localTime"], "2026-07-01T08:00:30");
    let zone = json!({ "revision": t["revision"], "zone": "America/New_York", "hourFormat": "12h" });
    assert_eq!(
        h.call(Method::PUT, &path, Some(&admin), Some(zone.clone())).await.0,
        StatusCode::FORBIDDEN
    );
    let (status, t, _) = h.call(Method::PUT, &path, Some(&owner), Some(zone.clone())).await;
    assert_eq!(status, StatusCode::OK, "{t}");
    assert_eq!(t["utcOffsetMinutes"], -300);
    assert_eq!(t["dst"]["enabled"], true);
    assert_eq!(
        (t["dst"]["end"]["month"].clone(), t["dst"]["end"]["week"].clone()),
        (json!(11), json!(1))
    );
    assert_eq!(t["hourFormat"], "12h");
    // Noon in New York in summer, set from the hub's clock.
    assert_eq!(t["localTime"], "2026-07-01T12:00:00");
    assert_eq!(t["driftSeconds"], 0);
    let (patch, at) = h.lan(|l| l.time_writes.last().cloned().unwrap());
    assert_eq!((patch.zone, patch.utc_offset_minutes, at), (None, Some(-300), now()));
    // Stale, and nonsense.
    assert_eq!(h.call(Method::PUT, &path, Some(&owner), Some(zone)).await.0, StatusCode::CONFLICT);
    let bad = json!({ "revision": t["revision"], "zone": "Mars/Olympus" });
    assert_eq!(h.call(Method::PUT, &path, Some(&owner), Some(bad)).await.0, StatusCode::BAD_REQUEST);
    let both = json!({ "revision": t["revision"], "zone": "UTC", "utcOffsetMinutes": 0 });
    assert_eq!(
        h.call(Method::PUT, &path, Some(&owner), Some(both)).await.0,
        StatusCode::BAD_REQUEST
    );
    // The clock alone, its settings as they are.
    let (status, synced, _) = h.call(Method::POST, &format!("{path}/sync"), Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK, "{synced}");
    assert_eq!(synced["utcOffsetMinutes"], -300);
    assert_eq!(h.lan(|l| l.time_writes.len()), 2);
}

// --------------------------------------------------------------- firmware

#[tokio::test]
async fn firmware_checks_and_uploads_need_the_owner_and_a_confirmation() {
    let h = harness().await;
    let owner = h.owner().await;
    let admin = h.invite(&owner, "admin").await;
    let id = h.add_camera(&owner).await;
    let path = format!("/v1/cameras/{id}/firmware");
    let (status, f, _) = h.call(Method::GET, &path, Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK, "{f}");
    assert_eq!((f["onlineCheck"].clone(), f["upload"].clone()), (json!(true), json!(true)));
    assert_eq!(f["fileTypes"], json!(["pak", "paks"]));
    assert_eq!(
        h.call(Method::POST, &format!("{path}/check"), Some(&admin), None).await.0,
        StatusCode::FORBIDDEN
    );
    let (status, check, _) = h.call(Method::POST, &format!("{path}/check"), Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK, "{check}");
    assert_eq!(
        (check["available"].clone(), check["version"].clone()),
        (json!(true), json!("v3.1.0.5000"))
    );
    let (_, f, _) = h.call(Method::GET, &path, Some(&owner), None).await;
    assert_eq!(f["lastCheck"]["available"], true);

    let upload = |name: &str, len: usize, confirm: bool, token: &str| {
        let mut req = Request::builder()
            .method(Method::POST)
            .uri(format!("{path}?name={name}"))
            .header("authorization", format!("Bearer {token}"))
            .header("content-type", "application/octet-stream");
        if confirm {
            req = req.header("x-camstead-confirm", "install");
        }
        req.body(Body::from(vec![7u8; len])).unwrap()
    };
    let mb = 1 << 20;
    assert_eq!(h.call_raw(upload("fw.pak", 2 * mb, true, &admin)).await.0, StatusCode::FORBIDDEN);
    for (name, len, confirm) in [
        ("fw.pak", 2 * mb, false),
        ("fw.zip", 2 * mb, true),
        ("a%26b.pak", 2 * mb, true),
        ("fw.pak", 1000, true),
    ] {
        let (status, err, _) = h.call_raw(upload(name, len, confirm, &owner)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{name}: {err}");
    }
    assert!(h.lan(|l| l.firmware.is_empty()));
    let (status, f, _) = h.call_raw(upload("fw.pak", 3 * mb, true, &owner)).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{f}");
    assert_eq!(f["installing"]["file"], "fw.pak");
    // Sent in the background; the camera installs it.
    let mut state = Value::Null;
    for _ in 0..200 {
        state = h.call(Method::GET, &path, Some(&owner), None).await.1["installing"]["state"].clone();
        if state == "installing" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(state, "installing");
    assert_eq!(h.lan(|l| l.firmware.clone()), vec![("fw.pak".to_string(), 3 * mb)]);
}

// ------------------------------------------------------ restart and reset

#[tokio::test]
async fn restart_now_and_a_reset_that_takes_the_camera_off_the_hub() {
    let h = harness().await;
    let owner = h.owner().await;
    let admin = h.invite(&owner, "admin").await;
    let id = h.add_camera(&owner).await;
    assert_eq!(
        h.call(Method::POST, &format!("/v1/cameras/{id}/restart"), Some(&admin), None)
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        h.call(Method::POST, &format!("/v1/cameras/{id}/restart"), Some(&owner), None)
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(h.lan(|l| l.restarts), 1);
    let reset = format!("/v1/cameras/{id}/factory-reset");
    let (status, _, _) = h.call(Method::POST, &reset, Some(&owner), Some(json!({ "confirm": "yes" }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(h.lan(|l| l.resets), 0);
    let (status, err, _) = h.call(Method::POST, &reset, Some(&owner), Some(json!({ "confirm": id }))).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{err}");
    assert_eq!(h.lan(|l| l.resets), 1);
    let (_, list, _) = h.call(Method::GET, "/v1/cameras", Some(&owner), None).await;
    assert_eq!(list["cameras"], json!([]));
}

// ---------------------------------------------------------------- network

#[tokio::test]
async fn network_changes_are_checked_and_the_hub_follows_the_camera() {
    let h = harness().await;
    let owner = h.owner().await;
    let admin = h.invite(&owner, "admin").await;
    let id = h.add_camera(&owner).await;
    let path = format!("/v1/cameras/{id}/network");
    let (status, n, _) = h.call(Method::GET, &path, Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK, "{n}");
    assert_eq!(
        n["services"][1],
        json!({ "kind": "https", "enabled": true, "port": 443, "needed": true })
    );
    assert_eq!(n["p2p"], true);
    let rev = n["revision"].clone();
    let put = |body: Value| h.call(Method::PUT, &path, Some(&owner), Some(body));

    assert_eq!(
        h.call(Method::PUT, &path, Some(&admin), Some(json!({ "revision": rev, "upnp": false })))
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    for (body, code) in [
        // A service the hub needs, router ports, a nonsense mask.
        (
            json!({ "revision": rev, "services": [{ "kind": "https", "enabled": false }] }),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({ "revision": rev, "services": [{ "kind": "rtsp", "port": 8554 }] }),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({ "revision": rev, "mode": "static", "address": "10.99.0.60", "mask": "255.0.255.0", "dnsAuto": false }),
            StatusCode::BAD_REQUEST,
        ),
        // A network the hub isn't on, the hub's own address.
        (
            json!({ "revision": rev, "mode": "static", "address": "10.98.0.60", "gateway": "10.98.0.1", "dnsAuto": false }),
            StatusCode::CONFLICT,
        ),
        (
            json!({ "revision": rev, "mode": "static", "address": "10.99.0.2", "dnsAuto": false }),
            StatusCode::CONFLICT,
        ),
        (json!({ "revision": "stale", "upnp": false }), StatusCode::CONFLICT),
    ] {
        let (status, err, _) = put(body.clone()).await;
        assert_eq!(status, code, "{body}: {err}");
    }
    assert!(h.lan(|l| l.cams[CAM].network.upnp == Some(true)));

    // UPnP off and ONVIF on: no move.
    let (status, n, _) = put(json!({ "revision": rev, "upnp": false, "services": [{ "kind": "onvif", "enabled": true }] })).await;
    assert_eq!(status, StatusCode::OK, "{n}");
    assert_eq!((n["upnp"].clone(), n.get("moving")), (json!(false), None));
    // Off, it never goes on again from here (router ports stay shut).
    let (status, err, _) = put(json!({ "revision": n["revision"], "upnp": true })).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{err}");

    // A fixed address on the hub's network: the hub follows it there.
    let (status, n, _) = put(json!({ "revision": n["revision"], "mode": "static", "address": "10.99.0.60", "dnsAuto": false })).await;
    assert_eq!(status, StatusCode::OK, "{n}");
    assert_eq!(n["moving"]["state"], "following");
    assert_eq!(
        (n["moving"]["from"].clone(), n["moving"]["to"].clone()),
        (json!(CAM), json!("10.99.0.60"))
    );
    let (state, i) = (h.state.clone(), id.clone());
    eventually("the camera followed", move || {
        state.cameras.get(&i).is_ok_and(|c| c.host == "10.99.0.60")
    })
    .await;
    assert_eq!(h.state.store.camera(&id).unwrap().unwrap().host, "10.99.0.60");
    let (status, n, _) = h.call(Method::GET, &path, Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK, "{n}");
    assert_eq!((n["moving"]["state"].clone(), n["mode"].clone()), (json!("moved"), json!("static")));
}

// The maker's cloud connection (2026-10-17, ADR 0043).
#[tokio::test]
async fn the_cloud_connection_is_the_owners_switch_and_the_camera_stays() {
    let h = harness().await;
    let owner = h.owner().await;
    let admin = h.invite(&owner, "admin").await;
    let id = h.add_camera(&owner).await;
    let path = format!("/v1/cameras/{id}/network");
    let (_, n, _) = h.call(Method::GET, &path, Some(&owner), None).await;
    assert_eq!(n["p2p"], true);
    // Admins read it; only the owner switches it.
    let off = json!({ "revision": n["revision"], "p2p": false });
    assert_eq!(
        h.call(Method::PUT, &path, Some(&admin), Some(off.clone())).await.0,
        StatusCode::FORBIDDEN
    );
    let (status, after, _) = h.call(Method::PUT, &path, Some(&owner), Some(off)).await;
    assert_eq!(status, StatusCode::OK, "{after}");
    assert_eq!((after["p2p"].clone(), after.get("moving")), (json!(false), None));
    assert!(h.lan(|l| l.cams[CAM].network.p2p == Some(false)));
    // Nothing else moved: the same address, the hub's services on.
    assert_eq!(after["address"], CAM);
    assert_eq!(h.state.cameras.get(&id).unwrap().status, CameraStatus::Online);
    // Back on, if the owner wants Reolink's app away from home.
    let (status, on, _) = h
        .call(
            Method::PUT,
            &path,
            Some(&owner),
            Some(json!({ "revision": after["revision"], "p2p": true })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{on}");
    assert_eq!(on["p2p"], true);
    // A camera without one: unsupported.
    h.lan(|l| {
        let c = l.cams.get_mut(CAM).unwrap();
        c.network = NetworkSettings {
            p2p: None,
            ..c.network.clone()
        }
        .sealed();
    });
    let (_, n, _) = h.call(Method::GET, &path, Some(&owner), None).await;
    assert!(n.get("p2p").is_none(), "{n}");
    let (status, err, _) = h
        .call(
            Method::PUT,
            &path,
            Some(&owner),
            Some(json!({ "revision": n["revision"], "p2p": false })),
        )
        .await;
    assert_eq!((status, err["error"]["code"].clone()), (StatusCode::CONFLICT, json!("unsupported")));
    let (_, log, _) = h.call(Method::GET, "/v1/audit", Some(&owner), None).await;
    assert!(
        log["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["action"] == "cameraSettings" && e["detail"] == "network")
    );
}

#[tokio::test]
async fn a_camera_the_router_moves_is_found_by_its_serial_and_others_are_tried_once() {
    let h = harness().await;
    let owner = h.owner().await;
    let id = h.add_camera(&owner).await;
    // Another camera with the same (factory) login and another serial.
    h.lan(|l| {
        l.cams.insert("10.99.0.70".into(), cam("OTHER001", "", "10.99.0.70"));
    });
    let path = format!("/v1/cameras/{id}/network");
    let (_, n, _) = h.call(Method::GET, &path, Some(&owner), None).await;
    let (status, n, _) = h
        .call(
            Method::PUT,
            &path,
            Some(&owner),
            Some(json!({ "revision": n["revision"], "dnsPrimary": "1.1.1.1", "dnsAuto": false })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{n}");
    // Static (the address the router gave, pinned), then back to DHCP: the
    // router moves it to .77.
    let (status, n, _) = h
        .call(
            Method::PUT,
            &path,
            Some(&owner),
            Some(json!({ "revision": n["revision"], "mode": "static" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{n}");
    let (_, n, _) = h.call(Method::GET, &path, Some(&owner), None).await;
    let (status, n, _) = h
        .call(
            Method::PUT,
            &path,
            Some(&owner),
            Some(json!({ "revision": n["revision"], "mode": "dhcp", "dnsAuto": true })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{n}");
    assert_eq!(n["moving"]["state"], "following");
    assert_eq!(n["moving"].get("to"), None);
    let (state, i) = (h.state.clone(), id.clone());
    eventually("the camera found at .77", move || {
        state.cameras.get(&i).is_ok_and(|c| c.host == "10.99.0.77")
    })
    .await;
    // The other camera got one login, its serial wasn't this one's.
    assert!(h.lan(|l| l.logins.iter().filter(|x| *x == "10.99.0.70").count()) <= 1);
    assert_eq!(h.state.store.camera(&id).unwrap().unwrap().host, "10.99.0.77");
}

#[tokio::test]
async fn a_camera_that_doesnt_come_back_is_lost_and_stays_where_the_hub_knew_it() {
    let h = harness().await;
    let owner = h.owner().await;
    let id = h.add_camera(&owner).await;
    let path = format!("/v1/cameras/{id}/network");
    let (_, n, _) = h.call(Method::GET, &path, Some(&owner), None).await;
    // It moves, and drops off the network on the way.
    let lan = Arc::clone(&h.lan);
    let (status, n, _) = h
        .call(
            Method::PUT,
            &path,
            Some(&owner),
            Some(json!({ "revision": n["revision"], "mode": "static", "address": "10.99.0.61", "dnsAuto": false })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{n}");
    lan.lock().unwrap().cams.clear();
    let admin = Arc::clone(&h.state.admin);
    let i = id.clone();
    eventually("the move lost", move || {
        admin.move_of(&i).is_some_and(|m| m.state == MoveState::Lost)
    })
    .await;
    assert_eq!(h.state.store.camera(&id).unwrap().unwrap().host, CAM);
    // It's back where it was told to go; Find looks again.
    h.lan(|l| {
        l.cams.insert("10.99.0.61".into(), cam(SERIAL, "", "10.99.0.61"));
    });
    let (status, m, _) = h.call(Method::POST, &format!("/v1/cameras/{id}/locate"), Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK, "{m}");
    let (state, i) = (h.state.clone(), id.clone());
    eventually("found again", move || state.cameras.get(&i).is_ok_and(|c| c.host == "10.99.0.61")).await;
}

// ------------------------------------------------------------- Wi-Fi (ADR 0045)

static LINES: Mutex<Vec<u8>> = Mutex::new(Vec::new());

/// Every log line of this test binary, every level, from every thread: the
/// process's own subscriber (a scoped one misses events whose callsite
/// another test thread cached first).
struct Logs;

impl Logs {
    fn capture() -> Self {
        static INSTALLED: std::sync::Once = std::sync::Once::new();
        INSTALLED.call_once(|| {
            let _ = tracing::subscriber::set_global_default(
                tracing_subscriber::fmt()
                    .with_max_level(tracing::Level::TRACE)
                    .with_ansi(false)
                    .with_writer(|| LogSink)
                    .finish(),
            );
        });
        Self
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&LINES.lock().unwrap()).into_owned()
    }
}

struct LogSink;

impl std::io::Write for LogSink {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        LINES.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

const WIFI_PASSWORD: &str = "correct-horse-battery-9";

/// `GET …/wifi` once the switch ended.
async fn wifi_ends(h: &Harness, owner: &str, id: &str) -> Value {
    let path = format!("/v1/cameras/{id}/wifi");
    for _ in 0..300 {
        let (status, w, _) = h.call(Method::GET, &path, Some(owner), None).await;
        if status == StatusCode::OK && w["change"]["state"] != "switching" {
            return w;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the switch never ended");
}

#[tokio::test]
async fn wifi_is_read_by_managers_switched_by_the_owner_and_the_hub_follows_it() {
    let logs = Logs::capture();
    let h = harness().await;
    let owner = h.owner().await;
    let admin = h.invite(&owner, "admin").await;
    let member = h.invite(&owner, "member").await;
    let id = h.add_camera(&owner).await;
    let path = format!("/v1/cameras/{id}/wifi");
    let (status, cam, _) = h.call(Method::GET, &format!("/v1/cameras/{id}"), Some(&owner), None).await;
    assert_eq!(
        (status, cam["capabilities"]["admin"]["wifi"].clone()),
        (StatusCode::OK, json!(true))
    );

    // Admins read it and the networks it sees; members don't.
    let (status, w, _) = h.call(Method::GET, &path, Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK, "{w}");
    assert_eq!(
        (w["ssid"].clone(), w["link"].clone(), w["band"].clone()),
        (json!("Home"), json!("wifi"), json!("2.4GHz"))
    );
    assert_eq!(w["signal"], json!({ "bars": 3, "raw": 3, "dbm": -61 }));
    assert_eq!((w["canTest"].clone(), w.get("change")), (json!(true), None));
    assert_eq!(h.call(Method::GET, &path, Some(&member), None).await.0, StatusCode::FORBIDDEN);
    let (status, seen, _) = h.call(Method::GET, &format!("{path}/networks"), Some(&admin), None).await;
    assert_eq!(status, StatusCode::OK, "{seen}");
    assert_eq!(seen["networks"][0], json!({ "ssid": "Home-5G", "bars": 4, "secured": true }));
    assert_eq!(seen["networks"].as_array().unwrap().len(), 3);

    let rev = w["revision"].clone();
    let switch = json!({ "revision": rev, "ssid": "Home-5G", "password": WIFI_PASSWORD });
    // Only the owner switches it; what Wi-Fi refuses, and a stale read.
    assert_eq!(
        h.call(Method::PUT, &path, Some(&admin), Some(switch.clone())).await.0,
        StatusCode::FORBIDDEN
    );
    for (body, code) in [
        (
            json!({ "revision": rev, "ssid": "Home-5G", "password": "short" }),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({ "revision": rev, "ssid": "", "password": WIFI_PASSWORD }),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({ "revision": rev, "ssid": "x".repeat(33), "password": WIFI_PASSWORD }),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({ "revision": "stale", "ssid": "Home-5G", "password": WIFI_PASSWORD }),
            StatusCode::CONFLICT,
        ),
    ] {
        let (status, err, _) = h.call(Method::PUT, &path, Some(&owner), Some(body.clone())).await;
        assert_eq!(status, code, "{body}: {err}");
    }
    // The camera's own test says no: nothing changes.
    h.lan(|l| l.join = Join::TestFails);
    let (status, err, _) = h.call(Method::PUT, &path, Some(&owner), Some(switch.clone())).await;
    assert_eq!(
        (status, err["error"]["code"].clone()),
        (StatusCode::CONFLICT, json!("wifi_test_failed"))
    );
    assert!(h.lan(|l| l.wifi_writes.is_empty() && l.cams[CAM].wifi.ssid == "Home"));

    // It joins: tested first, then written; the hub follows it to where the
    // new network put it, and reads which network it's on.
    h.lan(|l| l.join = Join::Works);
    let (status, w, text) = h.call(Method::PUT, &path, Some(&owner), Some(switch.clone())).await;
    assert_eq!(status, StatusCode::OK, "{w}");
    assert_eq!(
        (w["change"]["state"].clone(), w["change"]["ssid"].clone()),
        (json!("switching"), json!("Home-5G"))
    );
    assert!(!text.contains(WIFI_PASSWORD), "{text}");
    let w = wifi_ends(&h, &owner, &id).await;
    assert_eq!(
        (w["ssid"].clone(), w["change"]["state"].clone(), w["change"]["address"].clone()),
        (json!("Home-5G"), json!("joined"), json!("10.99.0.77"))
    );
    assert_eq!(h.state.cameras.get(&id).unwrap().host, "10.99.0.77");
    assert_eq!(h.state.store.camera(&id).unwrap().unwrap().host, "10.99.0.77");
    // The password reached the camera twice (its test, then the switch),
    // and nothing else.
    let sent = (String::from("Home-5G"), String::from(WIFI_PASSWORD));
    assert!(h.lan(|l| l.wifi_tests.last() == Some(&sent) && l.wifi_writes == vec![sent.clone()]));
    // The network page shows the move.
    let (_, n, _) = h.call(Method::GET, &format!("/v1/cameras/{id}/network"), Some(&owner), None).await;
    assert_eq!(n["moving"]["state"], "moved");
    // Audited without it; logged without it or the network's name.
    let (_, log, text) = h.call(Method::GET, "/v1/audit", Some(&owner), None).await;
    assert!(
        log["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["action"] == "cameraSettings" && e["detail"] == "wifi")
    );
    assert!(!text.contains(WIFI_PASSWORD));
    let logged = logs.text();
    assert!(logged.contains("camera switching Wi-Fi networks"), "{logged}");
    assert!(!logged.contains(WIFI_PASSWORD) && !logged.contains("Home-5G"), "{logged}");
}

#[tokio::test]
async fn a_lost_answer_is_followed_and_a_camera_that_stays_says_so() {
    let h = harness().await;
    let owner = h.owner().await;
    let id = h.add_camera(&owner).await;
    let path = format!("/v1/cameras/{id}/wifi");
    // No answer to the switch: it may have taken it, and it did.
    h.lan(|l| l.join = Join::LosesAnswer);
    let (_, w, _) = h.call(Method::GET, &path, Some(&owner), None).await;
    let (status, w, _) = h
        .call(
            Method::PUT,
            &path,
            Some(&owner),
            Some(json!({ "revision": w["revision"], "ssid": "Upstairs", "password": WIFI_PASSWORD })),
        )
        .await;
    assert_eq!((status, w["change"]["state"].clone()), (StatusCode::OK, json!("switching")), "{w}");
    let w = wifi_ends(&h, &owner, &id).await;
    assert_eq!(
        (w["change"]["state"].clone(), w["ssid"].clone()),
        (json!("joined"), json!("Upstairs"))
    );

    // It says yes and stays on the network it was on.
    h.lan(|l| l.join = Join::Stays);
    let (status, w, _) = h
        .call(
            Method::PUT,
            &path,
            Some(&owner),
            Some(json!({ "revision": w["revision"], "ssid": "Garden", "password": WIFI_PASSWORD })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{w}");
    let w = wifi_ends(&h, &owner, &id).await;
    assert_eq!(
        (w["change"]["state"].clone(), w["ssid"].clone()),
        (json!("stayed"), json!("Upstairs"))
    );
    assert_eq!(h.state.cameras.get(&id).unwrap().host, "10.99.0.77");
}

#[tokio::test]
async fn a_camera_that_never_joins_is_lost_until_it_comes_back() {
    let h = harness().await;
    let owner = h.owner().await;
    let id = h.add_camera(&owner).await;
    let path = format!("/v1/cameras/{id}/wifi");
    h.lan(|l| l.join = Join::Vanishes);
    let (_, w, _) = h.call(Method::GET, &path, Some(&owner), None).await;
    // An open network: no password.
    let (status, w, _) = h
        .call(
            Method::PUT,
            &path,
            Some(&owner),
            Some(json!({ "revision": w["revision"], "ssid": "Shed", "password": "" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{w}");
    // Lost: what it had, where the hub knew it.
    let w = wifi_ends(&h, &owner, &id).await;
    assert_eq!((w["change"]["state"].clone(), w["ssid"].clone()), (json!("lost"), json!("Home")));
    assert_eq!(h.state.store.camera(&id).unwrap().unwrap().host, CAM);
    // It turns up on the new network; Find looks again, and the switch ends.
    h.lan(|l| {
        let mut c = cam(SERIAL, "", "10.99.0.61");
        c.wifi = wifi("Shed", Link::Wifi);
        l.cams.insert("10.99.0.61".into(), c);
    });
    let (status, m, _) = h.call(Method::POST, &format!("/v1/cameras/{id}/locate"), Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK, "{m}");
    let (state, i) = (h.state.clone(), id.clone());
    eventually("found again", move || state.cameras.get(&i).is_ok_and(|c| c.host == "10.99.0.61")).await;
    let (status, w, _) = h.call(Method::GET, &path, Some(&owner), None).await;
    assert_eq!(status, StatusCode::OK, "{w}");
    assert_eq!(
        (w["change"]["state"].clone(), w["change"]["address"].clone()),
        (json!("joined"), json!("10.99.0.61"))
    );
}

#[tokio::test]
async fn a_camera_on_its_cable_keeps_the_network_and_one_without_wifi_says_so() {
    let h = harness().await;
    let owner = h.owner().await;
    h.lan(|l| l.cams.get_mut(CAM).unwrap().wifi = wifi("", Link::Lan));
    let id = h.add_camera(&owner).await;
    let path = format!("/v1/cameras/{id}/wifi");
    let (_, w, _) = h.call(Method::GET, &path, Some(&owner), None).await;
    assert_eq!((w["link"].clone(), w.get("signal")), (json!("lan"), None));
    let (status, w, _) = h
        .call(
            Method::PUT,
            &path,
            Some(&owner),
            Some(json!({ "revision": w["revision"], "ssid": "Home", "password": WIFI_PASSWORD })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{w}");
    assert_eq!(
        (w["change"]["state"].clone(), w["ssid"].clone(), w["change"]["address"].clone()),
        (json!("saved"), json!("Home"), json!(CAM))
    );
    // Nothing to follow: it never left.
    assert_eq!(h.state.admin.move_of(&id), None);
    assert_eq!(h.state.cameras.get(&id).unwrap().status, CameraStatus::Online);

    // A camera without Wi-Fi: unsupported, before anything reaches it.
    let h = harness().await;
    h.lan(|l| l.no_wifi = true);
    let owner = h.owner().await;
    let id = h.add_camera(&owner).await;
    let (status, err, _) = h.call(Method::GET, &format!("/v1/cameras/{id}/wifi"), Some(&owner), None).await;
    assert_eq!((status, err["error"]["code"].clone()), (StatusCode::CONFLICT, json!("unsupported")));
}
