//! Cloud recording through its routes (`contracts/recording.md`): an owner
//! asks for a plan, pays, the hub gets credentials scoped to exactly that
//! camera's streams, a plan change changes them, a lapse stops uploads and
//! the sweep deletes the clips 30 days later. In memory here; the same
//! scenario runs on DynamoDB Local with `make test-integration`.

use std::sync::Arc;

use bytes::Bytes;
use camstead_domain::plans::PlanState;
use camstead_domain::push::push_signing_input;
use camstead_domain::recording::{RecordingSubscription, product_id};
use camstead_plans::MemoryHubOwners;
use camstead_platform::App;
use camstead_platform::auth::mint_access;
use camstead_platform::clock::{Clock, FakeClock};
use camstead_platform::ed25519::Keypair;
use camstead_platform::jwt::KeySet;
use camstead_platform::rate_limit::RateLimiter;
use camstead_recording::{
    Access, DdbRecordingStore, FakeMinter, MemoryBucket, MemoryRecordingStore,
    MemoryRecordingSubscriptions, RecordingService, RecordingState, RecordingStore, Sweeper,
};
use camstead_rendezvous::{HubKeys, MemoryHubKeys};
use chrono::Duration;
use http::StatusCode;
use serde_json::{Value, json};

struct Harness {
    app: App,
    clock: Arc<FakeClock>,
    keys: Arc<KeySet>,
    owners: Arc<MemoryHubOwners>,
    subs: Arc<MemoryRecordingSubscriptions>,
    minter: Arc<FakeMinter>,
    bucket: Arc<MemoryBucket>,
    sweeper: Sweeper,
    hub_id: String,
    hub_key: Keypair,
    account: String,
}

const CAM: &str = "0192a8f0-0000-7000-8000-00000000c001";
const OTHER_CAM: &str = "0192a8f0-0000-7000-8000-00000000c002";
/// The FTPS ingest server's token.
const SERVER_TOKEN: &str = "ftps-server-token-for-the-tests-0123456789";

fn usage() -> Value {
    json!({ "mainBps": 3000000, "subBps": 1000000, "eventsPerDay": 50, "eventSecondsPerDay": 1250,
            "awayPermille": 500, "estimated": [] })
}

fn stream(stream: &str, record: &str, days: u32) -> Value {
    json!({ "stream": stream, "record": record, "retentionDays": days, "schedule": null })
}

impl Harness {
    async fn new(store: Arc<dyn RecordingStore>) -> Self {
        let clock = Arc::new(FakeClock::at_rfc3339("2026-10-12T12:00:00Z"));
        let keys = Arc::new(KeySet::generate_dev().unwrap());
        let hub_keys = Arc::new(MemoryHubKeys::new());
        let owners = Arc::new(MemoryHubOwners::default());
        let subs = Arc::new(MemoryRecordingSubscriptions::default());
        let minter = Arc::new(FakeMinter::default());
        let bucket = Arc::new(MemoryBucket::default());
        let service = Arc::new(RecordingService {
            store,
            subscriptions: subs.clone(),
            owners: owners.clone(),
            minter: minter.clone(),
            clock: clock.clone(),
        });
        let state = Arc::new(RecordingState {
            service: service.clone(),
            keys: keys.clone(),
            hub_keys: hub_keys.clone(),
            rate: RateLimiter::memory(),
            ftps: Some(camstead_recording::FtpsConfig {
                host: "ftps.test".into(),
                port: 21,
                server_token_hash: camstead_platform::ids::sha256_hex(SERVER_TOKEN),
            }),
        });
        let hub_key = Keypair::generate();
        let hub_id = uuid::Uuid::now_v7().to_string();
        hub_keys
            .register_or_check(&hub_id, &hub_key.public_key_b64(), clock.now_secs())
            .await
            .unwrap();
        let account = uuid::Uuid::now_v7().to_string();
        owners.link(&hub_id, &account);
        Self {
            app: App::new().mount(camstead_recording::router(state).into_service()),
            clock,
            keys,
            owners,
            subs,
            minter,
            sweeper: Sweeper {
                service,
                bucket: bucket.clone(),
            },
            bucket,
            hub_id,
            hub_key,
            account,
        }
    }

    async fn send(
        &self,
        method: &str,
        path: &str,
        body: Value,
        auth: Option<&str>,
    ) -> (StatusCode, Value) {
        let raw = if body.is_null() {
            vec![]
        } else {
            serde_json::to_vec(&body).unwrap()
        };
        let mut b = http::Request::builder()
            .method(method)
            .uri(path)
            .header("content-type", "application/json")
            .header("x-camstead-source-ip", "203.0.113.9");
        if let Some(account) = auth {
            let (token, _) = mint_access(
                &self.keys,
                self.clock.as_ref(),
                account,
                "session",
                camstead_domain::auth::UserKind::Member,
            )
            .unwrap();
            b = b.header("authorization", format!("Bearer {token}"));
        }
        let resp = self.app.handle(b.body(Bytes::from(raw)).unwrap()).await;
        let status = resp.status();
        let bytes = resp.into_body().collect().await.unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    async fn put(&self, cam: &str, streams: Vec<Value>) -> (StatusCode, Value) {
        let path = format!("/v1/recording/cameras/{}/{cam}", self.hub_id);
        let body = json!({ "name": "Porch", "streams": streams, "usage": usage() });
        self.send("PUT", &path, body, Some(&self.account)).await
    }

    async fn hub(&self) -> (StatusCode, Value) {
        self.signed(
            "/v1/recording/hub",
            json!({ "cameras": [
                { "cameraId": CAM, "name": "Porch", "usage": usage() },
                { "cameraId": OTHER_CAM, "name": "Garage", "usage": usage() },
            ] }),
        )
        .await
    }

    /// A POST signed by the hub.
    async fn signed(&self, path: &str, body: Value) -> (StatusCode, Value) {
        let body = serde_json::to_vec(&body).unwrap();
        let ts = self.clock.now_secs().to_string();
        let sig = self
            .hub_key
            .sign_b64(push_signing_input(&ts, &body).as_bytes());
        let req = http::Request::builder()
            .method("POST")
            .uri(path)
            .header("x-camstead-source-ip", "203.0.113.9")
            .header("X-Camstead-Hub", &self.hub_id)
            .header("X-Camstead-Timestamp", ts)
            .header("X-Camstead-Signature", sig)
            .body(Bytes::from(body))
            .unwrap();
        let resp = self.app.handle(req).await;
        let status = resp.status();
        let bytes = resp.into_body().collect().await.unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    fn pay(&self, cents: u32, state: PlanState) {
        self.subs.set(
            &self.account,
            Some(RecordingSubscription {
                product: product_id(cents),
                state,
                store: None,
                renews: true,
                expires_at: None,
                sandbox: false,
            }),
        );
    }

    /// The prefixes each mint was scoped to, then forgets them.
    fn minted(&self) -> Vec<(Access, Vec<String>)> {
        std::mem::take(&mut *self.minter.calls.lock().unwrap())
    }
}

async fn journey(h: Harness) {
    let hub = h.hub_id.clone();
    // Signed out, or not the hub's owner.
    assert_eq!(
        h.send("GET", "/v1/recording", Value::Null, None).await.0,
        StatusCode::UNAUTHORIZED
    );
    let stranger = uuid::Uuid::now_v7().to_string();
    let path = format!("/v1/recording/cameras/{hub}/{CAM}");
    let body =
        json!({ "name": "Porch", "streams": [stream("sub", "events", 7)], "usage": usage() });
    let (status, err) = h.send("PUT", &path, body, Some(&stranger)).await;
    assert_eq!(
        (status, err["error"]["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("not_hub_owner"))
    );
    // A bad plan.
    let (status, _) = h.put(CAM, vec![stream("sub", "events", 5)]).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = h
        .put(
            CAM,
            vec![stream("sub", "events", 7), stream("sub", "continuous", 7)],
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Asked, not paid: pending, and the hub uploads nothing.
    let (status, e) = h.put(CAM, vec![stream("sub", "events", 7)]).await;
    assert_eq!(status, StatusCode::OK, "{e}");
    assert_eq!(e["cameras"][0]["state"], "pending");
    assert_eq!(e["totalCents"], 129);
    assert_eq!(e["product"], "recording.tier.129");
    let (status, answer) = h.hub().await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(answer["cameras"], json!([]));
    assert!(answer["upload"].is_null());
    assert!(h.minted().is_empty(), "no credentials before payment");

    // Paid: the hub uploads sub events under exactly this camera's prefix.
    h.pay(129, PlanState::Active);
    let (_, answer) = h.hub().await;
    let prefix = format!("r7/{hub}/{CAM}/sub/");
    assert_eq!(answer["cameras"][0]["state"], "active");
    assert_eq!(
        answer["cameras"][0]["streams"][0]["prefix"],
        prefix.as_str()
    );
    assert_eq!(
        answer["cameras"].as_array().unwrap().len(),
        1,
        "the other camera has no plan"
    );
    assert!(
        answer["upload"]["sessionToken"]
            .as_str()
            .unwrap()
            .contains(&prefix)
    );
    let minted = h.minted();
    assert_eq!(minted[0], (Access::Upload, vec![prefix.clone()]));
    assert_eq!(minted[1].0, Access::Read);
    assert!(
        minted[1]
            .1
            .iter()
            .all(|p| p.contains(&format!("/{hub}/{CAM}/")))
    );
    assert_eq!(
        minted[1].1.len(),
        8,
        "every retention of this camera (1..180)"
    );
    assert!(
        minted
            .iter()
            .all(|(_, ps)| ps.iter().all(|p| !p.contains(OTHER_CAM)))
    );
    let checked: chrono::DateTime<chrono::Utc> =
        answer["checkAgainAt"].as_str().unwrap().parse().unwrap();
    assert_eq!(checked, h.clock.now() + Duration::minutes(15));

    // An upgrade (both streams, 30 days) waits for the bigger tier...
    let (_, e) = h
        .put(
            CAM,
            vec![
                stream("sub", "continuous", 30),
                stream("main", "events", 30),
            ],
        )
        .await;
    assert_eq!(e["cameras"][0]["state"], "active");
    assert_eq!(e["cameras"][0]["priceCents"], 129);
    assert_eq!(e["cameras"][0]["pending"]["priceCents"], 1244);
    assert_eq!(e["product"], "recording.tier.1499");
    let (_, answer) = h.hub().await;
    assert_eq!(answer["cameras"][0]["streams"].as_array().unwrap().len(), 1);
    h.minted();
    // ...and applies once the store has it: more streams, more retention.
    h.pay(1499, PlanState::Active);
    let (_, answer) = h.hub().await;
    let prefixes: Vec<&str> = answer["cameras"][0]["streams"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["prefix"].as_str().unwrap())
        .collect();
    assert_eq!(
        prefixes,
        vec![
            format!("r30/{hub}/{CAM}/sub/"),
            format!("r30/{hub}/{CAM}/main/")
        ]
    );
    assert_eq!(h.minted()[0].1.len(), 2);

    // Too large: refused, nothing changes.
    let (status, err) = h
        .put(OTHER_CAM, vec![stream("main", "continuous", 90)])
        .await;
    assert_eq!(
        (status, err["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("plan_too_large"))
    );

    // Clips land in the bucket (the hub's uploads, here by hand).
    for k in [
        format!("r7/{hub}/{CAM}/sub/2026-10-12/a.mp4.sealed"),
        format!("r30/{hub}/{CAM}/sub/2026-10-12/b.mp4.sealed"),
        format!("r30/{hub}/{CAM}/main/2026-10-12/c.mp4.sealed"),
        format!("r30/{hub}/{OTHER_CAM}/sub/2026-10-12/d.mp4.sealed"),
    ] {
        h.bucket.put(&k);
    }

    // The subscription expires: uploads stop, clips stay readable 30 days.
    h.clock.advance(Duration::days(31));
    h.pay(1499, PlanState::Expired);
    let ended_at = h.clock.now();
    let (_, answer) = h.hub().await;
    assert_eq!(answer["cameras"][0]["state"], "ended");
    assert!(answer["upload"].is_null(), "no uploads after a lapse");
    assert!(answer["read"].is_object(), "still readable");
    let (_, e) = h
        .send("GET", "/v1/recording", Value::Null, Some(&h.account))
        .await;
    assert_eq!(e["cameras"][0]["state"], "ended");
    let delete_at: chrono::DateTime<chrono::Utc> = e["cameras"][0]["deleteAt"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(delete_at, ended_at + Duration::days(30));

    // The sweep before then deletes only the r7 prefix retired a month ago.
    h.clock.advance(Duration::days(29));
    let report = h.sweeper.run_once().await.unwrap();
    assert_eq!(
        (report.prefixes_deleted, report.objects_deleted),
        (1, 1),
        "{report:?}"
    );
    assert_eq!(h.bucket.keys().len(), 3);
    // 30 days after the lapse: the camera's clips are gone, the stranger's stay.
    h.clock.advance(Duration::days(1));
    let report = h.sweeper.run_once().await.unwrap();
    assert_eq!(report.objects_deleted, 2, "{report:?}");
    assert_eq!(
        h.bucket.keys(),
        vec![format!("r30/{hub}/{OTHER_CAM}/sub/2026-10-12/d.mp4.sealed")]
    );
    let (_, answer) = h.hub().await;
    assert_eq!(answer["cameras"], json!([]));

    // The owner removes the camera: it's forgotten.
    let (_, e) = h.send("DELETE", &path, Value::Null, Some(&h.account)).await;
    assert_eq!(e["totalCents"], Value::Null, "{e}");
    h.sweeper.run_once().await.unwrap();
    let (_, e) = h
        .send("GET", "/v1/recording", Value::Null, Some(&h.account))
        .await;
    assert_eq!(e["cameras"], json!([]), "{e}");
    assert_eq!(
        e["subscription"]["state"], "expired",
        "the store's word stays"
    );

    // A hub nobody owns gets nothing.
    h.owners.unlink(&hub);
    let (_, answer) = h.hub().await;
    assert_eq!(answer["cameras"], json!([]));
}

#[tokio::test]
async fn a_plan_from_asking_to_deletion() {
    journey(Harness::new(Arc::new(MemoryRecordingStore::default())).await).await;
}

#[tokio::test]
#[ignore = "needs DynamoDB Local (make test-integration)"]
async fn a_plan_from_asking_to_deletion_on_dynamodb() {
    let (client, tables) = camstead_aws::ddb::testing::isolated_tables().await;
    journey(
        Harness::new(Arc::new(DdbRecordingStore::new(
            client.clone(),
            tables.hubs.clone(),
        )))
        .await,
    )
    .await;
    camstead_aws::ddb::drop_tables(&client, &tables).await;
}

#[tokio::test]
async fn unsigned_hubs_are_refused() {
    let h = Harness::new(Arc::new(MemoryRecordingStore::default())).await;
    let req = http::Request::builder()
        .method("POST")
        .uri("/v1/recording/hub")
        .header("x-camstead-source-ip", "203.0.113.9")
        .header("X-Camstead-Hub", &h.hub_id)
        .body(Bytes::from_static(b"{\"cameras\":[]}"))
        .unwrap();
    assert_eq!(h.app.handle(req).await.status(), StatusCode::UNAUTHORIZED);
}

impl Harness {
    /// The hub asking for its camera's FTPS login.
    async fn ftps_login(&self) -> (StatusCode, Value) {
        self.signed("/v1/recording/ftps", json!({ "cameraId": CAM }))
            .await
    }

    /// The ingest server asking who is behind a login.
    async fn ftps_auth(&self, token: &str, user: &str, password: &str) -> (StatusCode, Value) {
        let body = serde_json::to_vec(&json!({ "user": user, "password": password })).unwrap();
        let req = http::Request::builder()
            .method("POST")
            .uri("/v1/recording/ftps/auth")
            .header("content-type", "application/json")
            .header("x-camstead-source-ip", "198.51.100.7")
            .header("authorization", format!("Bearer {token}"))
            .body(Bytes::from(body))
            .unwrap();
        let resp = self.app.handle(req).await;
        let status = resp.status();
        let bytes = resp.into_body().collect().await.unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }
}

#[tokio::test]
async fn a_camera_uploads_itself_with_its_own_login() {
    ftps_journey(Harness::new(Arc::new(MemoryRecordingStore::default())).await).await;
}

#[tokio::test]
#[ignore = "needs DynamoDB Local (make test-integration)"]
async fn a_camera_uploads_itself_with_its_own_login_on_dynamodb() {
    let (client, tables) = camstead_aws::ddb::testing::isolated_tables().await;
    ftps_journey(
        Harness::new(Arc::new(DdbRecordingStore::new(
            client.clone(),
            tables.hubs.clone(),
        )))
        .await,
    )
    .await;
    camstead_aws::ddb::drop_tables(&client, &tables).await;
}

async fn ftps_journey(h: Harness) {
    let hub = h.hub_id.clone();
    // No plan for the camera: no login.
    assert_eq!(h.ftps_login().await.0, StatusCode::NOT_FOUND);

    assert_eq!(
        h.put(CAM, vec![stream("sub", "continuous", 7)]).await.0,
        StatusCode::OK
    );
    let (status, first) = h.ftps_login().await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (first["host"].as_str(), first["port"].as_u64()),
        (Some("ftps.test"), Some(21))
    );
    let (user, password) = (
        first["user"].as_str().unwrap(),
        first["password"].as_str().unwrap(),
    );
    // Short and plain, for a camera's small fields.
    assert!(user.len() <= 16 && user.starts_with('c'));
    assert!(password.len() == 32 && password.chars().all(|c| c.is_ascii_alphanumeric()));

    // Not paid yet: the camera is known, but uploads nothing.
    let (status, auth) = h.ftps_auth(SERVER_TOKEN, user, password).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (auth["hubId"].as_str(), auth["cameraId"].as_str()),
        (Some(hub.as_str()), Some(CAM))
    );
    assert!(auth["stream"].is_null() && auth["upload"].is_null());

    // Paid: its stream's prefix, and credentials for exactly that.
    h.pay(349, PlanState::Active);
    h.minted();
    let (_, auth) = h.ftps_auth(SERVER_TOKEN, user, password).await;
    let prefix = format!("r7/{hub}/{CAM}/sub/");
    assert_eq!(auth["stream"]["prefix"], prefix);
    assert_eq!(auth["stream"]["record"], "continuous");
    assert!(auth["upload"]["accessKeyId"].is_string() && auth["storage"]["bucket"].is_string());
    assert_eq!(h.minted(), vec![(Access::Upload, vec![prefix])]);

    // Anything else: refused alike.
    for (token, u, p) in [
        (SERVER_TOKEN, user, "0".repeat(32).as_str()),
        ("not-the-server-token-but-just-as-long-0123", user, password),
        (SERVER_TOKEN, "cnobody", password),
        ("", user, password),
    ] {
        assert_eq!(
            h.ftps_auth(token, u, p).await.0,
            StatusCode::UNAUTHORIZED,
            "{u}"
        );
    }

    // Encrypted with your key (ADR 0035): the account's public key goes to
    // the ingest; turned off, plain again.
    assert!(auth["sealTo"].is_null());
    let public = "j0DFrbaPJWJK5bIU6nZ6bslNgp09e14a0bpvPiE4KF8";
    let (status, key) = h
        .send(
            "PUT",
            "/v1/recording/clip-key",
            json!({ "publicKey": public }),
            Some(&h.account),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{key}");
    assert_eq!(key["keyId"], "7t2IPaCpRRWT3Ao45YP7dw", "the contract's id");
    let (_, auth) = h.ftps_auth(SERVER_TOKEN, user, password).await;
    assert_eq!(
        auth["sealTo"],
        json!({ "keyId": "7t2IPaCpRRWT3Ao45YP7dw", "publicKey": public })
    );
    assert_eq!(
        h.send(
            "DELETE",
            "/v1/recording/clip-key",
            Value::Null,
            Some(&h.account)
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    let (_, auth) = h.ftps_auth(SERVER_TOKEN, user, password).await;
    assert!(auth["sealTo"].is_null());
    h.minted();

    // A new login replaces the camera's last.
    let (_, second) = h.ftps_login().await;
    let (user2, password2) = (
        second["user"].as_str().unwrap(),
        second["password"].as_str().unwrap(),
    );
    assert_ne!(user2, user);
    assert_eq!(
        h.ftps_auth(SERVER_TOKEN, user, password).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        h.ftps_auth(SERVER_TOKEN, user2, password2).await.0,
        StatusCode::OK
    );

    // A lapse refuses uploads at the next login.
    h.pay(349, PlanState::Expired);
    let (status, auth) = h.ftps_auth(SERVER_TOKEN, user2, password2).await;
    assert_eq!(status, StatusCode::OK);
    assert!(auth["stream"].is_null() && auth["upload"].is_null());

    // A hub nobody owns gets no login.
    h.owners.unlink(&hub);
    assert_ne!(h.ftps_login().await.0, StatusCode::OK);
}

#[tokio::test]
async fn the_clip_keys_are_the_accounts_and_opaque() {
    let h = Harness::new(Arc::new(MemoryRecordingStore::default())).await;
    let me = Some(h.account.as_str());
    assert_eq!(
        h.send("GET", "/v1/recording/clip-key", Value::Null, me)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        h.send("GET", "/v1/recording/clip-keys", Value::Null, me)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    // Signed out, or not a key.
    let body = json!({ "publicKey": "j0DFrbaPJWJK5bIU6nZ6bslNgp09e14a0bpvPiE4KF8" });
    assert_eq!(
        h.send("PUT", "/v1/recording/clip-key", body.clone(), None)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    for bad in [
        "",
        "short",
        "j0DFrbaPJWJK5bIU6nZ6bslNgp09e14a0bpvPiE4KF8AAAA",
    ] {
        let (status, _) = h
            .send(
                "PUT",
                "/v1/recording/clip-key",
                json!({ "publicKey": bad }),
                me,
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}");
    }
    // A key with no camera plan yet is kept (turned on before the first plan).
    let (status, key) = h.send("PUT", "/v1/recording/clip-key", body, me).await;
    assert_eq!(status, StatusCode::OK);
    let (_, again) = h
        .send("GET", "/v1/recording/clip-key", Value::Null, me)
        .await;
    assert_eq!(again, key);

    // The keyring as the phone sealed it, back unchanged.
    let sealed = json!({ "sealed": "AAECAwQFBgcICQoLc2VhbGVkIGJ5IHRoZSBwaG9uZQ", "codeKeyId": "b3BhcXVlIHRvIHRoZSBjbG91ZA" });
    assert_eq!(
        h.send("PUT", "/v1/recording/clip-keys", sealed.clone(), me)
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    let (status, kept) = h
        .send("GET", "/v1/recording/clip-keys", Value::Null, me)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (&kept["sealed"], &kept["codeKeyId"]),
        (&sealed["sealed"], &sealed["codeKeyId"])
    );
    assert!(kept["updatedAt"].is_string());
    let not_b64 = json!({ "sealed": "not base64url!", "codeKeyId": "x" });
    assert_eq!(
        h.send("PUT", "/v1/recording/clip-keys", not_b64, me)
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    // Someone else's account has none of it.
    assert_eq!(
        h.send(
            "GET",
            "/v1/recording/clip-keys",
            Value::Null,
            Some("someone-else")
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn unlinked_hub_ftps_deletion_transfer_sweep_and_purge_are_isolated() {
    use camstead_platform::hooks::AccountHooks as _;

    let store = Arc::new(MemoryRecordingStore::default());
    let h = Harness::new(store.clone()).await;
    let me = Some(h.account.as_str());
    let hub = h.hub_id.clone();

    // Active plan + FTPS login + recorded clip in the bucket.
    h.pay(349, PlanState::Active);
    let plan =
        json!({ "name": "Porch", "streams": [stream("sub", "events", 7)], "usage": usage() });
    assert_eq!(
        h.send(
            "PUT",
            &format!("/v1/recording/cameras/{hub}/{CAM}"),
            plan.clone(),
            me,
        )
        .await
        .0,
        StatusCode::OK
    );
    let (status, login) = h.ftps_login().await;
    assert_eq!(status, StatusCode::OK);
    let (user, pass) = (
        login["user"].as_str().unwrap().to_string(),
        login["password"].as_str().unwrap().to_string(),
    );
    let (_, auth_ok) = h.ftps_auth(SERVER_TOKEN, &user, &pass).await;
    let prefix = auth_ok["stream"]["prefix"].as_str().unwrap().to_string();
    h.bucket.put(&format!("{prefix}2026-10-12/clip1.mp4"));

    // 1) Unlinking the hub immediately stops FTPS upload credentials AND still
    //    lets the former owner delete the camera plan (cleaning up REC#FTPS).
    h.owners.unlink(&hub);
    let (status, after_unlink) = h.ftps_auth(SERVER_TOKEN, &user, &pass).await;
    assert_eq!(status, StatusCode::OK);
    assert!(after_unlink["stream"].is_null() && after_unlink["upload"].is_null());

    assert_eq!(
        h.send(
            "DELETE",
            &format!("/v1/recording/cameras/{hub}/{CAM}"),
            Value::Null,
            me,
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(store.ftps_account(&user).await.unwrap(), None);
    // Removing one camera keeps the 30-day rule: nothing is queued for
    // deletion at once, and the purge pass leaves its clips.
    assert!(store.purges(None, 10).await.unwrap().is_empty());
    assert_eq!(h.sweeper.run_purges().await.unwrap().objects_deleted, 0);
    assert_eq!(h.bucket.keys().len(), 1);

    // 2) If a second account links the same hub and records to that prefix,
    //    the first account's 30-day retired sweep never deletes the new owner's clips.
    h.owners.link(&hub, "new-owner");
    h.clock.advance(Duration::days(31));
    let swept = h.sweeper.run_once().await.unwrap();
    assert_eq!(swept.objects_deleted, 0, "hub belongs to new-owner now");
    assert_eq!(h.bucket.keys().len(), 1);

    // 3) AccountHooks::purge removes all recording plans and FTPS logins.
    h.owners.link(&hub, &h.account);
    assert_eq!(
        h.send(
            "PUT",
            &format!("/v1/recording/cameras/{hub}/{CAM}"),
            plan,
            me
        )
        .await
        .0,
        StatusCode::OK
    );
    let (_, login2) = h.ftps_login().await;
    let user2 = login2["user"].as_str().unwrap().to_string();
    let hooks = camstead_recording::RecordingHooks {
        store: store.clone(),
        clock: h.clock.clone(),
    };
    hooks.purge(&h.account).await.unwrap();
    assert!(store.load(&h.account).await.unwrap().is_none());
    assert_eq!(store.ftps_account(&user2).await.unwrap(), None);
    // 4) ...and queues every clip of its cameras for deletion at once, which
    //    the purge pass deletes (the hub is unlinked by the homes purge).
    assert!(!store.purges(None, 10).await.unwrap().is_empty());
    h.owners.unlink(&hub);
    let purged = h.sweeper.run_purges().await.unwrap();
    assert_eq!((purged.objects_deleted, purged.purged_accounts), (1, 1));
    assert!(h.bucket.keys().is_empty());
}

#[tokio::test]
async fn a_bundle_never_measures_or_thins_a_hub_another_account_owns_now() {
    use camstead_domain::plans::CloudTier;

    let store = Arc::new(MemoryRecordingStore::default());
    let h = Harness::new(store.clone()).await;
    h.subs.set_cloud(&h.account, Some(CloudTier::Unlimited30));
    assert_eq!(h.hub().await.0, StatusCode::OK);
    let doc = store.load(&h.account).await.unwrap().unwrap().doc;
    assert_eq!(doc.bundle.cameras.len(), 2);
    let prefixes = doc.bundle_prefixes();
    assert!(!prefixes.is_empty());
    // Far past 120 % of the cap: the sweep would thin it were it still ours.
    let gb = 1024 * 1024 * 1024;
    h.bucket
        .put_sized(&format!("{}2026-10-11/clip.mp4", prefixes[0]), 400 * gb);

    // The hub changes hands; its clips are the new owner's now.
    h.owners.link(&h.hub_id, "new-owner");
    let swept = h.sweeper.run_once().await.unwrap();
    assert_eq!(
        (swept.days_thinned, swept.objects_deleted),
        (0, 0),
        "the previous owner's sweep never thins the new owner's clips"
    );
    assert_eq!(h.bucket.keys().len(), 1);
    let doc = store.load(&h.account).await.unwrap().unwrap().doc;
    assert!(doc.bundle.cameras.is_empty(), "{:?}", doc.bundle.cameras);
    assert_eq!(doc.bundle.used_bytes, 0);
    // And a month later neither the retired prefixes nor the bundle touch them.
    h.clock.advance(Duration::days(31));
    assert_eq!(h.sweeper.run_once().await.unwrap().objects_deleted, 0);
    assert_eq!(h.bucket.keys().len(), 1);
}

/// Per-camera plans are measured: far past what their price pays for, the
/// owner sees the camera stopped, its hub gets no upload credentials, no
/// clip is deleted, and it starts again when that much isn't stored any more.
#[tokio::test]
async fn a_per_camera_plan_far_past_its_price_stops_uploading() {
    use camstead_domain::recording::paid_bytes;

    let store = Arc::new(MemoryRecordingStore::default());
    let h = Harness::new(store.clone()).await;
    assert_eq!(
        h.put(CAM, vec![stream("sub", "events", 7)]).await.0,
        StatusCode::OK
    );
    h.pay(129, PlanState::Active);
    let (_, answer) = h.hub().await;
    let prefix = answer["cameras"][0]["streams"][0]["prefix"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(answer["upload"].is_object());

    let paid = paid_bytes(129);
    let key = format!("{prefix}2026-10-12/a.mp4");
    for (percent, level, uploads) in [
        (120, "ok", true),
        (150, "warn", true),
        (210, "full", false),
        (150, "full", false),
        (120, "ok", true),
    ] {
        h.bucket.put_sized(&key, paid / 100 * percent);
        let swept = h.sweeper.run_once().await.unwrap();
        assert_eq!((swept.measured, swept.objects_deleted), (1, 0));
        let account = Some(h.account.as_str());
        let (_, e) = h.send("GET", "/v1/recording", Value::Null, account).await;
        assert_eq!(e["ownStorage"]["level"], level, "{percent}");
        assert_eq!(e["ownStorage"]["capBytes"], paid);
        let state = if uploads { "active" } else { "ended" };
        assert_eq!(e["cameras"][0]["state"], state, "{percent}");
        assert_eq!(e["cameras"][0]["deleteAt"], Value::Null);
        let (_, answer) = h.hub().await;
        assert_eq!(answer["upload"].is_object(), uploads, "{percent}");
        assert!(answer["read"].is_object(), "clips stay readable");
        assert_eq!(answer["cameras"][0]["state"], state);
    }
    assert_eq!(h.bucket.keys().len(), 1);
}
