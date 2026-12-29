//! Access requests (ADR 0107, `contracts/hub-api.md` "Pairing"): once a hub
//! has an owner, its console code makes an access request that an owner or
//! admin approves with a role, or denies. Through the API, with a fake
//! clock (rule 8), and away from home through the rendezvous's `connect`
//! frames. The push notice and a rejoin beside a request: `tests/homes.rs`.

use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey};
use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use camstead_core::api::*;
use camstead_core::clock::{Clock, FakeClock};
use camstead_core::driver::{CameraDriver, ConnectRequest, DriverError, DriverEvent, DriverFactory, DriverInfo, StreamSource};
use camstead_hub::cameras::Notifier;
use camstead_hub::net::Interfaces;
use camstead_hub::state::AppState;
use camstead_hub::{HubOptions, api};
use chrono::{DateTime, Duration, Utc};
use futures::StreamExt;
use futures::stream::BoxStream;
use serde_json::{Value, json};
use sha2::Digest;
use tower::ServiceExt;

fn t(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
}

// ---------------------------------------------------------------- a fake camera

struct FakeDriver(String);

#[async_trait]
impl CameraDriver for FakeDriver {
    fn host(&self) -> &str {
        &self.0
    }
    fn stream_source(&self, stream: StreamId) -> StreamSource {
        StreamSource {
            url: format!("rtsp://127.0.0.1:9/{}", stream.as_str()),
            username: "u".into(),
            password: "p".into(),
        }
    }
    async fn snapshot(&self, _stream: StreamId) -> Result<bytes::Bytes, DriverError> {
        Ok(bytes::Bytes::from_static(&[0xff, 0xd8, 0xff, 0xd9]))
    }
    async fn ptz(&self, _req: &PtzRequest) -> Result<(), DriverError> {
        Ok(())
    }
    async fn siren(&self, _on: bool, _duration: Option<u32>) -> Result<(), DriverError> {
        Ok(())
    }
    async fn events(&self) -> Result<BoxStream<'static, DriverEvent>, DriverError> {
        Ok(futures::stream::pending().boxed())
    }
    async fn close(&self) {}
}

struct FakeFactory;

#[async_trait]
impl DriverFactory for FakeFactory {
    fn brand(&self) -> &'static str {
        "fake"
    }
    async fn connect(&self, req: &ConnectRequest) -> Result<(Arc<dyn CameraDriver>, DriverInfo), DriverError> {
        let info = DriverInfo {
            name: format!("Camera {}", req.host),
            model: Some("Fake 1".into()),
            firmware: None,
            serial: None,
            capabilities: Capabilities {
                snapshot: true,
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
        Ok((self.restore(&req.host, "", "", &json!({}))?, info))
    }
    fn restore(&self, host: &str, _u: &str, _p: &str, _x: &Value) -> Result<Arc<dyn CameraDriver>, DriverError> {
        Ok(Arc::new(FakeDriver(host.into())))
    }
}

// ---------------------------------------------------------------- the hub

struct Hub {
    state: AppState,
    app: Router,
    clock: Arc<FakeClock>,
    dir: PathBuf,
}

impl Drop for Hub {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

async fn hub() -> Hub {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let dir = std::env::temp_dir().join(format!("camstead-pair-requests-test-{}", camstead_core::ids::new_id()));
    let clock = Arc::new(FakeClock::new(t("2026-10-26T10:00:00Z")));
    let notifier: Notifier = Arc::new(|_c: &Camera, _e: &Event| {});
    let opts = HubOptions {
        data_dir: dir.clone(),
        interfaces: Interfaces {
            lan: vec![IpAddr::V4(Ipv4Addr::new(192, 168, 1, 76))],
            ..Default::default()
        },
        watch_network: false,
        watch_disk: false,
        advertise: Vec::new(),
        api_port: 8443,
        udp_port: 0,
        clock: clock.clone() as Arc<dyn Clock>,
        factories: vec![Arc::new(FakeFactory)],
        notifier,
        cloud_url: None,
        no_cloud: true,
        this_phone: false,
        hosted_cloud_url: "http://127.0.0.1:9".into(),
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
    Hub { state, app, clock, dir }
}

/// A phone's own Ed25519 key and the token it made (ADR 0107).
struct Phone {
    key: Ed25519KeyPair,
    public: String,
    token: String,
}

impl Phone {
    fn new() -> Self {
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        let key = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
        let public = URL_SAFE_NO_PAD.encode(key.public_key().as_ref());
        Phone {
            key,
            public,
            token: camstead_hub::pairing::random_secret(),
        }
    }

    fn token_hash(&self) -> String {
        hex::encode(sha2::Sha256::digest(self.token.as_bytes()))
    }

    /// `POST /v1/pair` as a new app sends it.
    fn asks(&self, code: &str, name: &str) -> Value {
        json!({ "code": code, "deviceName": name, "platform": "android", "publicKey": self.public,
                "requests": 1, "tokenHash": self.token_hash() })
    }
}

fn code_of(uri: &str) -> String {
    uri.split("&c=").nth(1).unwrap().split('&').next().unwrap().to_string()
}

impl Hub {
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
        let bytes = axum::body::to_bytes(resp.into_body(), 1 << 22).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    /// A console code, as `camstead-hub pair` and the first-run QR make.
    fn console_code(&self) -> String {
        code_of(&api::new_pairing_code(&self.state, None).unwrap().uri)
    }

    async fn owner(&self) -> String {
        let (status, body) = self
            .call(
                Method::POST,
                "/v1/pair",
                None,
                Some(Phone::new().asks(&self.console_code(), "Owner phone")),
            )
            .await;
        assert_eq!((status, body["role"].as_str()), (StatusCode::OK, Some("owner")), "{body}");
        body["token"].as_str().unwrap().to_string()
    }

    async fn invited(&self, by: &str, invite: Value, name: &str) -> String {
        let (status, link) = self.call(Method::POST, "/v1/invites", Some(by), Some(invite)).await;
        assert_eq!(status, StatusCode::OK, "{link}");
        let req = json!({ "code": code_of(link["uri"].as_str().unwrap()), "deviceName": name, "platform": "ios" });
        let (status, body) = self.call(Method::POST, "/v1/pair", None, Some(req)).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body["token"].as_str().unwrap().to_string()
    }

    /// The phone asks with a console code: the request's id.
    async fn ask(&self, phone: &Phone, name: &str) -> String {
        let (status, body) = self
            .call(Method::POST, "/v1/pair", None, Some(phone.asks(&self.console_code(), name)))
            .await;
        assert_eq!(status, StatusCode::ACCEPTED, "{body}");
        body["requestId"].as_str().unwrap().to_string()
    }

    async fn status(&self, phone: &Phone, id: &str) -> Value {
        let (status, body) = self
            .call(Method::GET, &format!("/v1/pair/requests/{id}"), Some(&phone.token), None)
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }

    async fn approve(&self, by: &str, id: &str, body: Value) -> (StatusCode, Value) {
        self.call(Method::POST, &format!("/v1/pair/requests/{id}/approve"), Some(by), Some(body))
            .await
    }

    async fn camera(&self, owner: &str, host: &str) -> String {
        let req = json!({ "brand": "fake", "host": host, "username": "admin", "password": "pw" });
        let (status, cam) = self.call(Method::POST, "/v1/cameras", Some(owner), Some(req)).await;
        assert_eq!(status, StatusCode::CREATED, "{cam}");
        cam["id"].as_str().unwrap().to_string()
    }

    async fn audit(&self, owner: &str) -> Vec<Value> {
        let (_, body) = self.call(Method::GET, "/v1/audit?limit=200", Some(owner), None).await;
        body["entries"].as_array().unwrap().clone()
    }

    async fn pending(&self, by: &str) -> Vec<String> {
        let (status, body) = self.call(Method::GET, "/v1/pair/requests", Some(by), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let list: PairRequestList = serde_json::from_value(body).unwrap();
        list.requests.into_iter().map(|r| r.id).collect()
    }
}

fn error_code(body: &Value) -> Option<&str> {
    body["error"]["code"].as_str()
}

// ---------------------------------------------------------------- the API

#[tokio::test]
async fn a_console_code_asks_once_the_hub_has_an_owner() {
    let h = hub().await;
    let owner = h.owner().await;
    let mut ws = h.state.ws.subscribe();

    // An older app (no `requests`): 403, and the code is still there.
    let code = h.console_code();
    let old = json!({ "code": code, "deviceName": "Old app", "platform": "android" });
    let (status, err) = h.call(Method::POST, "/v1/pair", None, Some(old)).await;
    assert_eq!((status, error_code(&err)), (StatusCode::FORBIDDEN, Some("approval_needed")));
    let fixture: ErrorBody = serde_json::from_str(include_str!("../../../../contracts/fixtures/hub/error_approval_needed.json")).unwrap();
    assert_eq!(fixture.error.code, "approval_needed");
    assert_eq!(h.state.store.device_count().unwrap(), 1, "nobody came in");

    // A new app: 202, no token from the hub; the code can start more.
    let phone = Phone::new();
    let (status, asked) = h.call(Method::POST, "/v1/pair", None, Some(phone.asks(&code, "Pixel 9"))).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{asked}");
    let requested: PairRequested = serde_json::from_value(asked.clone()).unwrap();
    assert!(asked.get("token").is_none());
    assert_eq!(requested.hub.id, h.state.identity.hub_id);
    assert_eq!(requested.expires_at, t("2026-10-27T10:00:00Z"), "a day to answer");
    // Without its key and token hash it can't ask.
    let mut half = Phone::new().asks(&code, "Half");
    half.as_object_mut().unwrap().remove("tokenHash");
    assert_eq!(h.call(Method::POST, "/v1/pair", None, Some(half)).await.0, StatusCode::BAD_REQUEST);

    // Owners and admins hear of it; its phone reads it with its own token.
    match ws.recv().await.unwrap() {
        WsMessage::PairRequest { request } => {
            assert_eq!(
                (request.id.as_str(), request.device_name.as_str()),
                (requested.request_id.as_str(), "Pixel 9")
            );
            assert!(!request.away);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(h.pending(&owner).await, std::slice::from_ref(&requested.request_id));
    assert_eq!(h.status(&phone, &requested.request_id).await, json!({ "state": "pending" }));
    let (status, _) = h
        .call(
            Method::GET,
            &format!("/v1/pair/requests/{}", requested.request_id),
            Some(&owner),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "another token can't read it");
    // Its token isn't a device token yet.
    assert_eq!(
        h.call(Method::GET, "/v1/cameras", Some(&phone.token), None).await.0,
        StatusCode::UNAUTHORIZED
    );
    let entries = h.audit(&owner).await;
    let asked = entries.iter().find(|e| e["action"] == "pairRequested").unwrap();
    assert_eq!(
        (asked["actor"].as_str(), asked["subject"].as_str()),
        (Some("Pixel 9"), Some("Pixel 9"))
    );
}

#[tokio::test]
async fn owners_and_admins_approve_with_a_role_scope_and_hours() {
    let h = hub().await;
    let owner = h.owner().await;
    let front = h.camera(&owner, "192.168.1.51").await;
    h.camera(&owner, "192.168.1.52").await;
    let admin = h.invited(&owner, json!({ "role": "admin" }), "Admin phone").await;
    let member = h.invited(&owner, json!({ "role": "member" }), "Member phone").await;
    let mut ws = h.state.ws.subscribe();

    // Members can't see or answer requests.
    let phone = Phone::new();
    let id = h.ask(&phone, "Kid tablet").await;
    assert_eq!(
        h.call(Method::GET, "/v1/pair/requests", Some(&member), None).await.0,
        StatusCode::FORBIDDEN
    );
    let viewer_body = json!({ "role": "viewer", "scope": { "all": false, "cameras": [front] },
                              "permissions": { "live": true, "history": false } });
    assert_eq!(h.approve(&member, &id, viewer_body.clone()).await.0, StatusCode::FORBIDDEN);
    // An admin can't make an admin, or ask for an unknown camera.
    assert_eq!(h.approve(&admin, &id, json!({ "role": "admin" })).await.0, StatusCode::FORBIDDEN);
    let unknown = json!({ "role": "viewer", "scope": { "all": false, "cameras": ["nope"] } });
    assert_eq!(h.approve(&admin, &id, unknown).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(h.status(&phone, &id).await["state"], "pending", "still waiting");

    // An admin approves a viewer of one camera, live only.
    let (status, device) = h.approve(&admin, &id, viewer_body).await;
    assert_eq!(status, StatusCode::CREATED, "{device}");
    let device: Device = serde_json::from_value(device).unwrap();
    assert_eq!((device.name.as_str(), device.role), ("Kid tablet", Role::Viewer));
    assert_eq!(device.scope.cameras, std::slice::from_ref(&front));
    assert!(device.permissions.live && !device.permissions.history);
    let status = h.status(&phone, &id).await;
    assert_eq!(status, json!({ "state": "approved", "role": "viewer", "deviceId": device.id }));
    // Its own token is its device token now: it sees its one camera.
    let (code, cams) = h.call(Method::GET, "/v1/cameras", Some(&phone.token), None).await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(cams["cameras"].as_array().unwrap().len(), 1);
    let stored = h.state.store.device(&device.id).unwrap().unwrap();
    assert_eq!(
        stored.public_key.as_deref(),
        Some(phone.public.as_str()),
        "its key, for away access"
    );
    // A second answer is refused.
    let (code, err) = h.approve(&owner, &id, json!({ "role": "member" })).await;
    assert_eq!((code, error_code(&err)), (StatusCode::CONFLICT, Some("request_closed")));
    let (code, err) = h
        .call(Method::POST, &format!("/v1/pair/requests/{id}/deny"), Some(&owner), None)
        .await;
    assert_eq!((code, error_code(&err)), (StatusCode::CONFLICT, Some("request_closed")));
    assert!(h.pending(&owner).await.is_empty());
    let mut closed = None;
    while let Ok(msg) = ws.try_recv() {
        if let WsMessage::PairRequestClosed { request_id, state } = msg {
            closed = Some((request_id, state));
        }
    }
    assert_eq!(closed, Some((id.clone(), PairRequestState::Approved)));
    let entries = h.audit(&owner).await;
    let approved = entries.iter().find(|e| e["action"] == "pairApproved").unwrap();
    assert_eq!(
        (
            approved["actor"].as_str(),
            approved["subject"].as_str(),
            approved["detail"].as_str()
        ),
        (Some("Admin phone"), Some("Kid tablet"), Some("viewer"))
    );
    assert!(
        entries
            .iter()
            .any(|e| e["action"] == "paired" && e["actor"] == "Kid tablet" && e["detail"] == "viewer")
    );

    // Each role the owner gives.
    let guest = json!({ "until": "2026-10-31T00:00:00.000Z" });
    for (body, role) in [
        (json!({ "role": "admin" }), Role::Admin),
        (json!({ "role": "member" }), Role::Member),
        (json!({ "role": "guest", "guest": guest, "expiresInMinutes": 60 }), Role::Guest),
    ] {
        let phone = Phone::new();
        let id = h.ask(&phone, "Another").await;
        let (status, device) = h.approve(&owner, &id, body).await;
        assert_eq!(status, StatusCode::CREATED, "{device}");
        let device: Device = serde_json::from_value(device).unwrap();
        assert_eq!(device.role, role);
        assert_eq!(h.status(&phone, &id).await["role"], role.as_str());
        if role == Role::Guest {
            assert_eq!(device.guest.map(|g| g.until), Some(t("2026-10-31T00:00:00Z")));
        }
    }
    // A guest needs an end date.
    let id = h.ask(&Phone::new(), "No end").await;
    assert_eq!(h.approve(&owner, &id, json!({ "role": "guest" })).await.0, StatusCode::BAD_REQUEST);
    // Unknown requests.
    assert_eq!(
        h.approve(&owner, "nope", json!({ "role": "member" })).await.0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn denied_cancelled_and_expired_requests() {
    let h = hub().await;
    let owner = h.owner().await;

    // Denied: the phone reads it; its token stays nobody's.
    let phone = Phone::new();
    let id = h.ask(&phone, "Stranger").await;
    let (status, _) = h
        .call(Method::POST, &format!("/v1/pair/requests/{id}/deny"), Some(&owner), None)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(h.status(&phone, &id).await, json!({ "state": "denied" }));
    assert_eq!(
        h.call(Method::GET, "/v1/cameras", Some(&phone.token), None).await.0,
        StatusCode::UNAUTHORIZED
    );
    let entries = h.audit(&owner).await;
    let denied = entries.iter().find(|e| e["action"] == "pairDenied").unwrap();
    assert_eq!(
        (denied["actor"].as_str(), denied["subject"].as_str()),
        (Some("Owner phone"), Some("Stranger"))
    );

    // Cancelled by its phone: gone.
    let quitter = Phone::new();
    let id = h.ask(&quitter, "Quitter").await;
    let path = format!("/v1/pair/requests/{id}");
    assert_eq!(h.call(Method::DELETE, &path, Some(&owner), None).await.0, StatusCode::NOT_FOUND);
    assert_eq!(
        h.call(Method::DELETE, &path, Some(&quitter.token), None).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        h.call(Method::GET, &path, Some(&quitter.token), None).await.0,
        StatusCode::NOT_FOUND
    );
    assert!(h.pending(&owner).await.is_empty());

    // Pending for a day, then expired (the guests' tick), then forgotten.
    let late = Phone::new();
    let id = h.ask(&late, "Late").await;
    h.clock.advance(Duration::hours(23));
    h.state.check_guests().await;
    assert_eq!(h.status(&late, &id).await["state"], "pending");
    let mut ws = h.state.ws.subscribe();
    h.clock.advance(Duration::hours(1));
    assert_eq!(h.status(&late, &id).await["state"], "expired", "read as expired at once");
    let (code, err) = h.approve(&owner, &id, json!({ "role": "member" })).await;
    assert_eq!((code, error_code(&err)), (StatusCode::CONFLICT, Some("request_closed")));
    h.state.check_guests().await;
    assert!(matches!(
        ws.try_recv().unwrap(),
        WsMessage::PairRequestClosed {
            state: PairRequestState::Expired,
            ..
        }
    ));
    assert!(h.pending(&owner).await.is_empty());
    h.clock.advance(Duration::hours(23));
    h.state.check_guests().await;
    assert_eq!(h.status(&late, &id).await["state"], "expired", "kept a day");
    h.clock.advance(Duration::hours(1));
    h.state.check_guests().await;
    let (status, _) = h
        .call(Method::GET, &format!("/v1/pair/requests/{id}"), Some(&late.token), None)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "forgotten");
    assert!(h.state.store.pair_request(&id).unwrap().is_none());
}

#[tokio::test]
async fn at_most_five_wait_one_per_phone_and_five_per_code() {
    let h = hub().await;
    let owner = h.owner().await;

    // The same phone asking again replaces its request.
    let phone = Phone::new();
    let first = h.ask(&phone, "Pixel 9").await;
    let mut ws = h.state.ws.subscribe();
    let again = h.ask(&phone, "Pixel 9").await;
    assert_ne!(first, again);
    assert_eq!(h.pending(&owner).await, std::slice::from_ref(&again));
    assert!(matches!(
        ws.try_recv().unwrap(),
        WsMessage::PairRequestClosed { state: PairRequestState::Cancelled, ref request_id } if *request_id == first
    ));

    // One code starts five requests (it isn't used up), then it's spent.
    let (status, _) = h
        .call(Method::POST, &format!("/v1/pair/requests/{again}/deny"), Some(&owner), None)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let code = h.console_code();
    let mut started = Vec::new();
    for i in 0..5 {
        let (status, body) = h
            .call(
                Method::POST,
                "/v1/pair",
                None,
                Some(Phone::new().asks(&code, &format!("Phone {i}"))),
            )
            .await;
        assert_eq!(status, StatusCode::ACCEPTED, "{body}");
        started.push(body["requestId"].as_str().unwrap().to_string());
    }
    assert_eq!(h.pending(&owner).await, started);
    // Five are waiting: a sixth is refused, whatever the code.
    let (status, err) = h
        .call(Method::POST, "/v1/pair", None, Some(Phone::new().asks(&h.console_code(), "Sixth")))
        .await;
    assert_eq!((status, error_code(&err)), (StatusCode::TOO_MANY_REQUESTS, Some("rate_limited")));
    // Once one is answered there's room, but the spent code can't start another.
    let (status, _) = h
        .call(Method::POST, &format!("/v1/pair/requests/{}/deny", started[0]), Some(&owner), None)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, err) = h
        .call(Method::POST, "/v1/pair", None, Some(Phone::new().asks(&code, "Sixth")))
        .await;
    assert_eq!((status, error_code(&err)), (StatusCode::BAD_REQUEST, Some("pairing_code_invalid")));
    assert_eq!(h.ask(&Phone::new(), "Sixth").await.len(), 36, "another code can");
    // Nor past its ten minutes.
    let fresh = h.console_code();
    h.clock.advance(Duration::minutes(11));
    let (status, err) = h
        .call(Method::POST, "/v1/pair", None, Some(Phone::new().asks(&fresh, "Late")))
        .await;
    assert_eq!((status, error_code(&err)), (StatusCode::BAD_REQUEST, Some("pairing_code_invalid")));
}

#[tokio::test]
async fn invites_and_owner_codes_pair_directly() {
    let h = hub().await;
    let owner = h.owner().await;

    // An invite pairs at once, even from a new app that could ask.
    let (_, link) = h
        .call(Method::POST, "/v1/invites", Some(&owner), Some(json!({ "role": "viewer" })))
        .await;
    let phone = Phone::new();
    let (status, paired) = h
        .call(
            Method::POST,
            "/v1/pair",
            None,
            Some(phone.asks(&code_of(link["uri"].as_str().unwrap()), "Invited")),
        )
        .await;
    assert_eq!((status, paired["role"].as_str()), (StatusCode::OK, Some("viewer")), "{paired}");
    assert!(paired["token"].is_string(), "the hub's token, as before");
    // So does `POST /v1/pairing-codes` (older apps' member link).
    let (_, link) = h.call(Method::POST, "/v1/pairing-codes", Some(&owner), None).await;
    let old = json!({ "code": code_of(link["uri"].as_str().unwrap()), "deviceName": "Old app", "platform": "ios" });
    let (status, paired) = h.call(Method::POST, "/v1/pair", None, Some(old)).await;
    assert_eq!((status, paired["role"].as_str()), (StatusCode::OK, Some("member")));
    assert!(h.pending(&owner).await.is_empty());

    // `camstead-hub pair --owner`: the shell counts as the owner. The phone
    // that scans it becomes the owner, the old owner an admin.
    let code = camstead_hub::pairing::random_secret();
    let grant = camstead_store::CodeGrant {
        role: Some(Role::Owner),
        ..Default::default()
    };
    let expires = camstead_hub::pairing::expires_at(h.clock.now());
    h.state
        .store
        .insert_invite(&camstead_hub::pairing::hash_secret(&code), None, &expires, &grant)
        .unwrap();
    let (status, paired) = h
        .call(Method::POST, "/v1/pair", None, Some(Phone::new().asks(&code, "Recovered")))
        .await;
    assert_eq!((status, paired["role"].as_str()), (StatusCode::OK, Some("owner")), "{paired}");
    let new_owner = paired["token"].as_str().unwrap();
    assert_eq!(
        h.call(Method::GET, "/v1/devices/current", Some(new_owner), None).await.1["role"],
        "owner"
    );
    assert_eq!(
        h.call(Method::GET, "/v1/devices/current", Some(&owner), None).await.1["role"],
        "admin"
    );
    let owners = h
        .state
        .store
        .devices()
        .unwrap()
        .into_iter()
        .filter(|d| d.role == Role::Owner)
        .count();
    assert_eq!(owners, 1, "one owner");
    let entries = h.audit(new_owner).await;
    assert!(
        entries
            .iter()
            .any(|e| e["action"] == "roleChanged" && e["subject"] == "Owner phone" && e["detail"] == "admin")
    );
}

#[tokio::test]
async fn the_first_phone_is_still_the_owner() {
    let h = hub().await;
    // An older app on a fresh hub: owner, as before.
    let old = json!({ "code": h.console_code(), "deviceName": "First", "platform": "android" });
    let (status, paired) = h.call(Method::POST, "/v1/pair", None, Some(old)).await;
    assert_eq!((status, paired["role"].as_str()), (StatusCode::OK, Some("owner")));
}

#[tokio::test]
async fn a_long_poll_wakes_when_the_request_is_answered() {
    let h = Arc::new(hub().await);
    let owner = h.owner().await;
    let phone = Arc::new(Phone::new());
    let id = h.ask(&phone, "Waiting").await;

    let waiting = {
        let (h, phone, id) = (Arc::clone(&h), Arc::clone(&phone), id.clone());
        tokio::spawn(async move {
            let started = std::time::Instant::now();
            let (status, body) = h
                .call(Method::GET, &format!("/v1/pair/requests/{id}?wait=25"), Some(&phone.token), None)
                .await;
            (status, body, started.elapsed())
        })
    };
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert!(!waiting.is_finished(), "held while pending");
    let (status, _) = h.approve(&owner, &id, json!({ "role": "member" })).await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, body, took) = waiting.await.unwrap();
    assert_eq!(
        (status, body["state"].as_str(), body["role"].as_str()),
        (StatusCode::OK, Some("approved"), Some("member"))
    );
    assert!(took < std::time::Duration::from_secs(5), "{took:?}");
}

// ---------------------------------------------------------------- away from home

fn proof(code: &str, session: &str, public: &str, token_hash: &str) -> String {
    let key = aws_lc_rs::hmac::Key::new(aws_lc_rs::hmac::HMAC_SHA256, &sha2::Sha256::digest(code.as_bytes()));
    let tag = aws_lc_rs::hmac::sign(&key, camstead_hub::remote::pair_message(session, public, token_hash).as_bytes());
    URL_SAFE_NO_PAD.encode(tag.as_ref())
}

/// A `connect` frame from "pair", signed with the phone's key.
fn frame(phone: &Phone, body: &Value, session: &str, sent_at: DateTime<Utc>) -> Value {
    let body = URL_SAFE_NO_PAD.encode(body.to_string());
    let signature = URL_SAFE_NO_PAD.encode(phone.key.sign(camstead_hub::remote::envelope_message(session, 1, &body).as_bytes()));
    json!({
        "type": "connect",
        "sessionId": session,
        "envelope": { "from": "pair", "seq": 1, "sentAt": camstead_core::time::format(&sent_at), "body": body, "signature": signature },
    })
}

fn pair_body(phone: &Phone, code: &str, session: &str, requests: Option<u32>) -> Value {
    let mut body = json!({ "kind": "pair", "publicKey": phone.public, "deviceName": "Away phone", "platform": "ios",
                           "tokenHash": phone.token_hash(), "proof": proof(code, session, &phone.public, &phone.token_hash()) });
    if let Some(r) = requests {
        body["requests"] = json!(r);
    }
    body
}

impl Hub {
    /// Hands `frame` to the hub as the rendezvous would; the hub's signed
    /// answer's body, or None when it didn't answer.
    async fn connect(&self, frame: Value) -> Option<Value> {
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        let session = frame["sessionId"].as_str().unwrap().to_string();
        if camstead_hub::remote::handle_connect(&self.state, &frame, &tx).await.is_err() {
            return None;
        }
        let reply = rx.try_recv().ok()?;
        assert_eq!(reply["sessionId"], session.as_str());
        let env = &reply["envelope"];
        UnparsedPublicKey::new(&ED25519, URL_SAFE_NO_PAD.decode(&self.state.identity.public_key).unwrap())
            .verify(
                camstead_hub::remote::envelope_message(&session, 1, env["body"].as_str().unwrap()).as_bytes(),
                &URL_SAFE_NO_PAD.decode(env["signature"].as_str().unwrap()).unwrap(),
            )
            .expect("signed by the hub");
        Some(serde_json::from_slice(&URL_SAFE_NO_PAD.decode(env["body"].as_str().unwrap()).unwrap()).unwrap())
    }

    async fn pair_status(&self, phone: &Phone, id: &str) -> Option<Value> {
        let session = camstead_core::ids::new_id();
        let body = json!({ "kind": "pairStatus", "requestId": id });
        self.connect(frame(phone, &body, &session, self.clock.now())).await
    }
}

#[tokio::test]
async fn away_from_home_a_phone_asks_and_polls_through_the_rendezvous() {
    let h = hub().await;
    let owner = h.owner().await;
    let code = h.console_code();
    let phone = Phone::new();
    let now = h.clock.now();

    // An older app: a signed refusal.
    let session = camstead_core::ids::new_id();
    let old = h
        .connect(frame(&phone, &pair_body(&phone, &code, &session, None), &session, now))
        .await;
    assert_eq!(old, Some(json!({ "kind": "error", "code": "approval_needed" })));

    // A new app: `requested`, with the hub.
    let session = camstead_core::ids::new_id();
    let asked = h
        .connect(frame(&phone, &pair_body(&phone, &code, &session, Some(1)), &session, now))
        .await
        .unwrap();
    assert_eq!(asked["kind"], "requested");
    assert_eq!(asked["hub"]["id"], h.state.identity.hub_id.as_str());
    let id = asked["requestId"].as_str().unwrap().to_string();
    let mut without_kind = asked.clone();
    without_kind.as_object_mut().unwrap().remove("kind");
    let requested: PairRequested = serde_json::from_value(without_kind).unwrap();
    assert_eq!(requested.expires_at, now + Duration::hours(24));
    let listed: Vec<Value> = h.call(Method::GET, "/v1/pair/requests", Some(&owner), None).await.1["requests"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(
        (listed[0]["id"].as_str(), listed[0]["away"].as_bool()),
        (Some(id.as_str()), Some(true))
    );

    // `pairStatus`, signed with the request's key.
    assert_eq!(
        h.pair_status(&phone, &id).await,
        Some(json!({ "kind": "pairStatus", "state": "pending" }))
    );
    // Another key, or an unknown request: no answer.
    assert_eq!(h.pair_status(&Phone::new(), &id).await, None);
    assert_eq!(h.pair_status(&phone, "nope").await, None);
    // The same session again: no answer (a replay).
    let session = camstead_core::ids::new_id();
    let poll = frame(&phone, &json!({ "kind": "pairStatus", "requestId": id }), &session, now);
    assert!(h.connect(poll.clone()).await.is_some());
    assert_eq!(h.connect(poll).await, None);

    // Approved: its role and device; it opens sessions with its key.
    let (status, device) = h.approve(&owner, &id, json!({ "role": "member" })).await;
    assert_eq!(status, StatusCode::CREATED);
    let status = h.pair_status(&phone, &id).await.unwrap();
    assert_eq!(
        status,
        json!({ "kind": "pairStatus", "state": "approved", "role": "member", "deviceId": device["id"] })
    );
    let stored = h.state.store.device(device["id"].as_str().unwrap()).unwrap().unwrap();
    assert_eq!(stored.public_key.as_deref(), Some(phone.public.as_str()));
    let entries = h.audit(&owner).await;
    let asked = entries.iter().find(|e| e["action"] == "pairRequested").unwrap();
    assert_eq!(asked["detail"], "away");
}

/// `contracts/fixtures/signaling/pair_status.json`: the Dart app signs the
/// same `pairStatus` and checks the hub's answer the same way.
#[test]
fn pair_status_fixture_verifies() {
    let fixture: Value = serde_json::from_str(include_str!("../../../../contracts/fixtures/signaling/pair_status.json")).unwrap();
    let s = |k: &str| fixture[k].as_str().unwrap().to_string();
    let device = Ed25519KeyPair::from_seed_unchecked(&URL_SAFE_NO_PAD.decode(s("deviceSeed")).unwrap()).unwrap();
    assert_eq!(URL_SAFE_NO_PAD.encode(device.public_key().as_ref()), s("publicKey"));
    let hub = Ed25519KeyPair::from_seed_unchecked(&URL_SAFE_NO_PAD.decode(s("hubSeed")).unwrap()).unwrap();
    assert_eq!(URL_SAFE_NO_PAD.encode(hub.public_key().as_ref()), s("hubPublicKey"));
    let session = s("sessionId");
    for (name, key) in [("envelope", device.public_key().as_ref()), ("reply", hub.public_key().as_ref())] {
        let env = &fixture[name];
        let body = env["body"].as_str().unwrap();
        UnparsedPublicKey::new(&ED25519, key)
            .verify(
                camstead_hub::remote::envelope_message(&session, env["seq"].as_u64().unwrap(), body).as_bytes(),
                &URL_SAFE_NO_PAD.decode(env["signature"].as_str().unwrap()).unwrap(),
            )
            .unwrap_or_else(|_| panic!("{name} signature"));
        let decoded: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(body).unwrap()).unwrap();
        assert_eq!(decoded, fixture[format!("{name}Body")], "{name}");
    }
    assert_eq!(fixture["envelope"]["from"], "pair");
    // Each answer is a `PairRequestStatus` plus its kind.
    for case in fixture["answers"].as_array().unwrap() {
        let mut status = case.clone();
        assert_eq!(status.as_object_mut().unwrap().remove("kind"), Some(json!("pairStatus")));
        let parsed: PairRequestStatus = serde_json::from_value(status.clone()).unwrap();
        assert_eq!(serde_json::to_value(parsed).unwrap(), status);
    }
    let mut requested = fixture["requested"].clone();
    assert_eq!(requested.as_object_mut().unwrap().remove("kind"), Some(json!("requested")));
    let parsed: PairRequested = serde_json::from_value(requested.clone()).unwrap();
    assert_eq!(serde_json::to_value(parsed).unwrap(), requested);
}
