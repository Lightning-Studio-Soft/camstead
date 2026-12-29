//! RTSPS cameras through the API (ADR 0055), against the fake RTSPS camera:
//! a pasted `rtsps://` link and a brand preset (Wyze, RTSPS first) added
//! with the certificate pinned, video and a manual recording over TLS, a
//! changed certificate refused (`certificateChanged`, `409
//! certificate_changed` for live view) until the owner accepts it, and the
//! pin kept across a restart of the hub.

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
use camstead_rtsps::fake::{Codec, FakeCamera, Options};
use serde_json::{Value, json};
use tower::ServiceExt;

struct Hub {
    state: AppState,
    app: Router,
    owner: String,
}

async fn hub(dir: &std::path::Path) -> Hub {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let notifier: Notifier = Arc::new(|_: &Camera, _: &Event| {});
    let factories: Vec<Arc<dyn DriverFactory>> = vec![Arc::new(camstead_rtsp::RtspFactory)];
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

    /// A member, through an invite.
    async fn member(&self) -> String {
        let (_, invite) = self
            .call(Method::POST, "/v1/invites", &self.owner, Some(json!({ "role": "member" })))
            .await;
        let code = invite["uri"]
            .as_str()
            .unwrap()
            .split("&c=")
            .nth(1)
            .unwrap()
            .split('&')
            .next()
            .unwrap()
            .to_string();
        let req = Request::builder()
            .method(Method::POST)
            .uri("/v1/pair")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({ "code": code, "deviceName": "Member", "platform": "android" }).to_string(),
            ))
            .unwrap();
        let resp = self.app.clone().oneshot(req).await.unwrap();
        let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap();
        serde_json::from_slice::<Value>(&bytes).unwrap()["token"]
            .as_str()
            .unwrap()
            .to_string()
    }

    async fn camera(&self, id: &str) -> Value {
        self.call(Method::GET, &format!("/v1/cameras/{id}"), &self.owner, None).await.1
    }

    /// The camera, once `ok` says so (15 s at most).
    async fn camera_until(&self, id: &str, what: &str, ok: impl Fn(&Value) -> bool) -> Value {
        for _ in 0..150 {
            let c = self.camera(id).await;
            if ok(&c) {
                return c;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("{what}: {}", self.camera(id).await);
    }

    fn frames(&self, id: &str, stream: StreamId) -> u64 {
        self.state
            .engine
            .source(&SourceKey::new(id, stream))
            .map_or(0, |s| s.frames_total())
    }

    fn stored_pin(&self, id: &str) -> Option<String> {
        let record = self.state.store.camera(id).unwrap().unwrap();
        let info: Value = serde_json::from_str(&record.info_json).unwrap();
        info["tlsPin"].as_str().map(str::to_string)
    }
}

fn temp_dir() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("camstead-rtsps-test-{}", camstead_core::ids::new_id()))
}

#[tokio::test]
async fn a_pasted_rtsps_link_plays_records_and_keeps_its_certificate() {
    let o = Options::default();
    let cam = FakeCamera::start(o.clone()).await;
    let dir = temp_dir();
    let h = hub(&dir).await;
    let (status, added) = h
        .call(
            Method::POST,
            "/v1/cameras",
            &h.owner,
            Some(json!({
                "brand": "rtsp", "host": "", "username": o.username, "password": o.password, "name": "Porch",
                "mainUrl": cam.url("/stream1"), "subUrl": cam.url("/stream0"),
            })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{added}");
    let id = added["id"].as_str().unwrap().to_string();
    let codecs: Vec<&str> = added["streams"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["codec"].as_str().unwrap())
        .collect();
    assert_eq!(codecs, ["h265", "h264"], "H.265 main, H.264 sub");
    assert!(added.get("certificateChanged").is_none());
    assert_eq!(h.stored_pin(&id), Some(cam.fingerprint()), "pinned when added");
    let record = h.state.store.camera(&id).unwrap().unwrap();
    assert!(!record.info_json.contains(&o.password), "no password in what's stored");
    assert!(
        !record.info_json.contains("\"extra\":{\"tlsPin\""),
        "the pin is the hub's, not the driver's"
    );

    h.camera_until(&id, "online over TLS", |c| c["status"] == "online").await;
    let before = h.frames(&id, StreamId::Sub);
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert!(h.frames(&id, StreamId::Sub) > before, "frames keep coming");

    // A manual recording of the H.265 main stream, over TLS too.
    let (status, rec) = h
        .call(
            Method::POST,
            &format!("/v1/cameras/{id}/recording"),
            &h.owner,
            Some(json!({ "stream": "main" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{rec}");
    let clip = rec["clip"]["id"].as_str().unwrap().to_string();
    tokio::time::sleep(Duration::from_millis(3500)).await;
    let (status, stopped) = h
        .call(Method::DELETE, &format!("/v1/cameras/{id}/recording/{clip}"), &h.owner, None)
        .await;
    assert!(status.is_success(), "{status} {stopped}");
    let mut duration = 0;
    for _ in 0..50 {
        let (_, meta) = h.call(Method::GET, &format!("/v1/clips/{clip}/meta"), &h.owner, None).await;
        duration = meta["durationMs"].as_u64().unwrap_or(0);
        if duration > 0 && meta["recording"] == false {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(duration >= 1000, "a clip of the H.265 stream: {duration} ms");
    let file = std::fs::read(dir.join("clips").join(format!("{clip}.mp4"))).unwrap();
    assert!(file.windows(4).any(|w| w == b"hvc1"), "H.265 in the file");

    // A new hub on the same data: the same pin, no new trust.
    drop(h);
    let h = hub(&dir).await;
    h.camera_until(&id, "online again", |c| c["status"] == "online").await;
    assert_eq!(h.stored_pin(&id), Some(cam.fingerprint()));
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn a_changed_certificate_waits_for_the_owner() {
    let o = Options {
        streams: vec![("/live".into(), Codec::H264)],
        // Talk goes over its own TLS connection: the same pin applies.
        backchannel: true,
        ..Options::default()
    };
    let cam = FakeCamera::start(o.clone()).await;
    let dir = temp_dir();
    let h = hub(&dir).await;
    let member = h.member().await;
    let talks = |h: &Hub, id: &str| {
        let (cameras, id) = (std::sync::Arc::clone(&h.state.cameras), id.to_string());
        async move {
            match cameras.open_talk(&id).await {
                Ok(mut t) => {
                    t.close().await;
                    true
                }
                Err(_) => false,
            }
        }
    };
    let (status, added) = h
        .call(
            Method::POST,
            "/v1/cameras",
            &h.owner,
            Some(json!({ "brand": "rtsp", "host": "", "username": o.username, "password": o.password, "mainUrl": cam.url("/live") })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{added}");
    let id = added["id"].as_str().unwrap().to_string();
    let first = cam.fingerprint();
    h.camera_until(&id, "online", |c| c["status"] == "online").await;
    assert_eq!(added["capabilities"]["talk"], true, "a back-channel over TLS");
    assert!(talks(&h, &id).await, "talk over TLS with the pin it was added with");

    // Reset, or someone else at its address: another certificate.
    let next = cam.change_certificate();
    let changed = h
        .camera_until(&id, "the change shows", |c| c.get("certificateChanged").is_some())
        .await;
    assert_eq!(changed["certificateChanged"], json!({ "pinned": first, "offered": next }));
    let describes = cam.seen().describes;
    let offer = json!({ "stream": "sub", "sdp": "v=0" });
    let (status, err) = h.call(Method::POST, &format!("/v1/cameras/{id}/live"), &member, Some(offer)).await;
    assert_eq!(
        (status, err["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("certificate_changed")),
        "{err}"
    );
    assert!(!talks(&h, &id).await, "no talk to the new certificate either");

    let accept = |fp: &str| json!({ "fingerprint": fp });
    let path = format!("/v1/cameras/{id}/certificate");
    let (status, _) = h.call(Method::POST, &path, &member, Some(accept(&next))).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "the owner's only");
    let (status, err) = h.call(Method::POST, &path, &h.owner, Some(accept(&"ab".repeat(32)))).await;
    assert_eq!(
        (status, err["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("certificate_changed")),
        "not the one it offers: {err}"
    );
    let (status, _) = h.call(Method::POST, &path, &h.owner, Some(accept("nope"))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(h.stored_pin(&id), Some(first.clone()), "nothing changed yet");
    assert_eq!(cam.seen().describes, describes, "no login went to the new certificate");

    let (status, camera) = h.call(Method::POST, &path, &h.owner, Some(accept(&next.to_uppercase()))).await;
    assert_eq!(status, StatusCode::OK, "{camera}");
    assert!(camera.get("certificateChanged").is_none(), "{camera}");
    assert_eq!(h.stored_pin(&id), Some(next.clone()));
    h.camera_until(&id, "online with the new certificate", |c| c["status"] == "online")
        .await;
    assert!(talks(&h, &id).await, "talk follows the accepted certificate");
    let (status, err) = h.call(Method::POST, &path, &h.owner, Some(accept(&next))).await;
    assert_eq!(
        (status, err["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("certificate_unchanged"))
    );
    // The activity log names it.
    let (_, audit) = h.call(Method::GET, "/v1/audit", &h.owner, None).await;
    assert!(audit.to_string().contains("certificate"), "{audit}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The Wyze preset (RTSPS on 322 by default, plain RTSP on 554 once it's
/// turned off). A test can't listen on either, so the camera's port goes
/// with its address: one that isn't the preset's is tried over TLS first,
/// then as plain RTSP.
#[tokio::test]
async fn the_wyze_preset_tries_rtsps_first_then_plain_rtsp() {
    let wyze = camstead_presets::catalog().get("wyze").unwrap();
    let rtsp = wyze.rtsp.as_ref().unwrap();
    let tls = rtsp.tls.as_ref().unwrap();
    assert_eq!((tls.ports.as_slice(), rtsp.ports.as_slice()), (&[322][..], &[554][..]));
    assert_eq!(tls.main, "rtsps://{host}:{port}/stream0");
    assert!(wyze.listed());

    let o = Options::default();
    let dir = temp_dir();
    let h = hub(&dir).await;
    let add = |port: u16| json!({ "preset": "wyze", "host": format!("127.0.0.1:{port}"), "username": o.username, "password": o.password });

    let cam = FakeCamera::start(o.clone()).await;
    let (status, body) = h.call(Method::POST, "/v1/cameras", &h.owner, Some(add(cam.port()))).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!((body["name"].as_str(), body["model"].as_str()), (Some("Wyze"), Some("Wyze")));
    let id = body["id"].as_str().unwrap().to_string();
    assert_eq!(h.stored_pin(&id), Some(cam.fingerprint()));
    let record = h.state.store.camera(&id).unwrap().unwrap();
    assert!(record.info_json.contains(&cam.url("/stream0")), "{}", record.info_json);
    h.camera_until(&id, "online over TLS", |c| c["status"] == "online").await;

    // RTSPS turned off in the Wyze app: plain RTSP on the same port.
    let plain = FakeCamera::start(Options { plain: true, ..o.clone() }).await;
    let (status, body) = h.call(Method::POST, "/v1/cameras", &h.owner, Some(add(plain.port()))).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let id = body["id"].as_str().unwrap().to_string();
    assert_eq!(h.stored_pin(&id), None, "no certificate for plain RTSP");
    let record = h.state.store.camera(&id).unwrap().unwrap();
    assert!(record.info_json.contains(&plain.url("/stream0")), "{}", record.info_json);
    assert_eq!(plain.seen().refused, 0);
    h.camera_until(&id, "online", |c| c["status"] == "online").await;

    // A wrong password over TLS stops there: no second login over plain RTSP.
    let other = FakeCamera::start(o.clone()).await;
    let mut wrong = add(other.port());
    wrong["password"] = json!("wrong");
    let (status, body) = h.call(Method::POST, "/v1/cameras", &h.owner, Some(wrong)).await;
    assert_eq!(
        (status, body["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("camera_auth_failed"))
    );
    assert_eq!(other.seen().refused, 1, "one try");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Cameras behind one console (one TLS server) are accepted together.
#[tokio::test]
async fn one_accept_covers_every_camera_behind_the_same_server() {
    let o = Options {
        audio: false,
        ..Options::default()
    };
    let console = FakeCamera::start(o.clone()).await;
    let elsewhere = FakeCamera::start(o.clone()).await;
    let dir = temp_dir();
    let h = hub(&dir).await;
    let mut ids = Vec::new();
    for url in [console.url("/stream0"), console.url("/stream1"), elsewhere.url("/stream0")] {
        let (status, body) = h
            .call(
                Method::POST,
                "/v1/cameras",
                &h.owner,
                Some(json!({ "brand": "rtsp", "host": "", "username": o.username, "password": o.password, "mainUrl": url })),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        ids.push(body["id"].as_str().unwrap().to_string());
    }
    for id in &ids {
        h.camera_until(id, "online", |c| c["status"] == "online").await;
    }
    let next = console.change_certificate();
    for id in &ids[..2] {
        h.camera_until(id, "the change shows", |c| c.get("certificateChanged").is_some())
            .await;
    }
    let (status, _) = h
        .call(
            Method::POST,
            &format!("/v1/cameras/{}/certificate", ids[0]),
            &h.owner,
            Some(json!({ "fingerprint": next })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    for id in &ids[..2] {
        assert_eq!(h.stored_pin(id), Some(next.clone()));
        h.camera_until(id, "online again", |c| {
            c["status"] == "online" && c.get("certificateChanged").is_none()
        })
        .await;
    }
    assert_eq!(h.stored_pin(&ids[2]), Some(elsewhere.fingerprint()), "another server's is its own");
    let _ = std::fs::remove_dir_all(&dir);
}

/// UniFi Protect's pasted link stays on TLS (without `?enableSrtp`, which is
/// for UDP); a console whose TLS doesn't answer gets the same stream as
/// plain RTSP (7447 in place of 7441 on a real console).
#[tokio::test]
async fn a_unifi_link_stays_on_tls_or_falls_back_to_plain_rtsp() {
    // The token in the path is the login: any password goes.
    let o = Options {
        username: "protect".into(),
        password: String::new(),
        streams: vec![("/AbCdEf123".into(), Codec::H264)],
        audio: false,
        ..Options::default()
    };
    let dir = temp_dir();
    let h = hub(&dir).await;
    let paste = |port: u16| {
        json!({ "preset": "unifi-protect-link", "host": "", "username": "protect", "password": "",
                "mainUrl": format!("rtsps://127.0.0.1:{port}/AbCdEf123?enableSrtp") })
    };
    let main_url = |h: &Hub, id: &str| {
        let record = h.state.store.camera(id).unwrap().unwrap();
        serde_json::from_str::<Value>(&record.info_json).unwrap()["extra"]["mainUrl"].clone()
    };

    let tls = FakeCamera::start(o.clone()).await;
    let (status, body) = h.call(Method::POST, "/v1/cameras", &h.owner, Some(paste(tls.port()))).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let id = body["id"].as_str().unwrap().to_string();
    assert_eq!(main_url(&h, &id), json!(tls.url("/AbCdEf123")), "on TLS, without ?enableSrtp");
    assert_eq!(h.stored_pin(&id), Some(tls.fingerprint()));
    h.camera_until(&id, "online over TLS", |c| c["status"] == "online").await;

    let plain = FakeCamera::start(Options { plain: true, ..o }).await;
    let (status, body) = h.call(Method::POST, "/v1/cameras", &h.owner, Some(paste(plain.port()))).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let id = body["id"].as_str().unwrap().to_string();
    assert_eq!(main_url(&h, &id), json!(plain.url("/AbCdEf123")), "the same stream, plain");
    assert_eq!(h.stored_pin(&id), None);
    let _ = std::fs::remove_dir_all(&dir);
}
