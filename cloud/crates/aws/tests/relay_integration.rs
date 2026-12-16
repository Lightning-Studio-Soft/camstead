//! The push relay on DynamoDB Local with a fake FCM. Run with
//! `make test-integration`.

use std::sync::Arc;

use bytes::Bytes;
use camstead_aws::Tables;
use camstead_aws::ddb::{self, testing};
use camstead_domain::push::push_signing_input;
use camstead_platform::App;
use camstead_platform::clock::{Clock, FakeClock};
use camstead_platform::ed25519::{self, Keypair};

use camstead_aws::DdbHubKeys;
use camstead_relay::FakeFcm;
use camstead_relay::push::{self, PushLimits, PushState};
use camstead_rendezvous::HubKeys;
use chrono::Duration;
use http::StatusCode;
use serde_json::{Value, json};

struct Harness {
    app: App,
    clock: Arc<FakeClock>,
    fcm: Arc<FakeFcm>,
    hub_id: String,
    key: Keypair,
    client: aws_sdk_dynamodb::Client,
    tables: Tables,
}

impl Harness {
    async fn new(limits: PushLimits) -> Self {
        let (client, tables) = testing::isolated_tables().await;
        let clock = Arc::new(FakeClock::at_rfc3339("2026-10-04T12:00:30Z"));
        let dyn_clock: Arc<dyn Clock> = clock.clone();
        let hub_keys = Arc::new(DdbHubKeys::new(client.clone(), tables.hubs.clone()));
        let hub_id = uuid::Uuid::new_v4().to_string();
        let key = Keypair::generate();
        hub_keys
            .register_or_check(&hub_id, &key.public_key_b64(), clock.now_secs())
            .await
            .unwrap();
        let fcm = Arc::new(FakeFcm::new());
        let state = Arc::new(PushState {
            hub_keys,
            fcm: fcm.clone(),
            rate: camstead_aws::rate_limiter(client.clone(), tables.hubs.clone()),
            answers: camstead_aws::idempotency(client.clone(), tables.hubs.clone()),
            clock: dyn_clock,
            limits,
            plans: None,
        });
        Self {
            app: App::new().mount(push::router(state).into_service()),
            clock,
            fcm,
            hub_id,
            key,
            client,
            tables,
        }
    }

    async fn post(
        &self,
        body: &[u8],
        headers: &[(&str, String)],
    ) -> (StatusCode, Value, Option<String>) {
        let mut b = http::Request::builder()
            .method("POST")
            .uri("/v1/relay/push")
            .header("x-camstead-source-ip", "203.0.113.7");
        for (k, v) in headers {
            b = b.header(*k, v);
        }
        let resp = self
            .app
            .handle(b.body(Bytes::copy_from_slice(body)).unwrap())
            .await;
        let status = resp.status();
        let retry = resp
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let raw = resp.into_body().collect().await.unwrap();
        (
            status,
            serde_json::from_slice(&raw).unwrap_or(Value::Null),
            retry,
        )
    }

    /// A correctly signed request from the registered hub.
    async fn signed(&self, body: &Value) -> (StatusCode, Value, Option<String>) {
        let raw = body.to_string();
        let ts = self.clock.now_secs().to_string();
        let headers = [
            ("x-camstead-hub", self.hub_id.clone()),
            (
                "x-camstead-signature",
                self.key
                    .sign_b64(push_signing_input(&ts, raw.as_bytes()).as_bytes()),
            ),
            ("x-camstead-timestamp", ts),
        ];
        self.post(raw.as_bytes(), &headers).await
    }

    async fn cleanup(self) {
        ddb::drop_tables(&self.client, &self.tables).await;
    }
}

type Headers<'a> = Vec<(&'a str, String)>;

fn message(token: &str, n: u8) -> Value {
    json!({ "provider": "fcm", "token": token, "priority": "high", "collapseKey": "camera-1",
        "ttlSeconds": 600, "ciphertext": ed25519::encode_b64url(&[n; 96]) })
}

fn body(tokens: &[&str]) -> Value {
    json!({ "messages": tokens.iter().enumerate().map(|(i, t)| message(t, i as u8)).collect::<Vec<_>>() })
}

#[tokio::test]
#[ignore = "needs DynamoDB Local (make test-integration)"]
async fn signed_pushes_are_sent_and_dead_tokens_reported() {
    let h = Harness::new(PushLimits::default()).await;
    let (s, v, _) = h.signed(&body(&["phone-a", "invalid-phone-b"])).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        v,
        json!({ "results": [{ "status": "sent" }, { "status": "invalid_token" }] })
    );
    let sent = h.fcm.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["token"], "phone-a");
    assert_eq!(
        sent[0]["data"]["ciphertext"],
        message("phone-a", 0)["ciphertext"]
    );
    assert_eq!(
        sent[0]["apns"]["payload"]["aps"]["alert"]["title"],
        "Camstead"
    );

    // The same body again, freshly signed (a hub retry): the stored answer,
    // nothing re-sent.
    h.clock.advance(Duration::seconds(5));
    let (s, again, _) = h.signed(&body(&["phone-a", "invalid-phone-b"])).await;
    assert_eq!((s, &again), (StatusCode::OK, &v));
    // A byte-for-byte replay inside the window: same.
    let raw = body(&["phone-a", "invalid-phone-b"]).to_string();
    let ts = h.clock.now_secs().to_string();
    let replay = h.headers(&ts, &h.sign(&ts, raw.as_bytes()));
    for _ in 0..2 {
        let (s, v2, _) = h.post(raw.as_bytes(), &replay).await;
        assert_eq!((s, &v2), (StatusCode::OK, &v));
    }
    assert_eq!(h.fcm.sent().len(), 1);
    h.cleanup().await;
}

impl Harness {
    fn sign(&self, ts: &str, body: &[u8]) -> String {
        self.key.sign_b64(push_signing_input(ts, body).as_bytes())
    }

    fn headers(&self, ts: &str, signature: &str) -> Headers<'static> {
        vec![
            ("x-camstead-hub", self.hub_id.clone()),
            ("x-camstead-timestamp", ts.to_string()),
            ("x-camstead-signature", signature.to_string()),
        ]
    }
}

#[tokio::test]
#[ignore = "needs DynamoDB Local (make test-integration)"]
async fn signatures_keys_and_timestamps_are_checked() {
    let h = Harness::new(PushLimits::default()).await;
    let raw = body(&["phone-a"]).to_string();
    let now = h.clock.now_secs();
    let ts = now.to_string();
    let good_sig = h.sign(&ts, raw.as_bytes());
    let stale = (now - 301).to_string();
    let later = (now + 1).to_string();
    let with_hub = |hub: &str, ts: &str, sig: &str| -> Headers<'static> {
        vec![
            ("x-camstead-hub", hub.to_string()),
            ("x-camstead-timestamp", ts.to_string()),
            ("x-camstead-signature", sig.to_string()),
        ]
    };
    let old_format = h.key.sign_b64(
        format!(
            "camstead-push:{}",
            camstead_platform::ids::sha256_hex(raw.as_bytes())
        )
        .as_bytes(),
    );
    let cases: Vec<(&str, Headers, &[u8])> = vec![
        (
            "tampered body",
            h.headers(&ts, &good_sig),
            br#"{"messages":[]}"#,
        ),
        (
            "other key",
            h.headers(
                &ts,
                &Keypair::generate().sign_b64(push_signing_input(&ts, raw.as_bytes()).as_bytes()),
            ),
            raw.as_bytes(),
        ),
        (
            "unknown hub",
            with_hub(&uuid::Uuid::new_v4().to_string(), &ts, &good_sig),
            raw.as_bytes(),
        ),
        (
            "stale timestamp, correctly signed",
            h.headers(&stale, &h.sign(&stale, raw.as_bytes())),
            raw.as_bytes(),
        ),
        (
            "timestamp changed after signing",
            h.headers(&later, &good_sig),
            raw.as_bytes(),
        ),
        (
            "signature without the timestamp (old format)",
            h.headers(&ts, &old_format),
            raw.as_bytes(),
        ),
        (
            "missing signature",
            vec![
                ("x-camstead-hub", h.hub_id.clone()),
                ("x-camstead-timestamp", ts.clone()),
            ],
            raw.as_bytes(),
        ),
        (
            "hub id not a uuid",
            with_hub("hub-1", &ts, &good_sig),
            raw.as_bytes(),
        ),
    ];
    for (name, headers, payload) in cases {
        let (s, v, _) = h.post(payload, &headers).await;
        assert_eq!(
            (s, v["error"]["code"].as_str()),
            (StatusCode::UNAUTHORIZED, Some("bad_signature")),
            "{name}: {v}"
        );
    }
    assert!(h.fcm.sent().is_empty());
    // Signed but malformed: 400.
    let (s, v, _) = h
        .signed(&json!({ "messages": [{ "provider": "fcm", "token": "t", "ciphertext": "AAAA" }] }))
        .await;
    assert_eq!(
        (s, v["error"]["code"].as_str()),
        (StatusCode::BAD_REQUEST, Some("bad_request"))
    );
    let (s, _, _) = h
        .signed(
            &json!({ "messages": [{ "provider": "apns", "token": "t", "ciphertext": "AAAA" }] }),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    // A hub clock up to 300 s ahead is fine when it signs what it sends.
    let ahead = (now + 299).to_string();
    let (s, v, _) = h
        .post(
            raw.as_bytes(),
            &h.headers(&ahead, &h.sign(&ahead, raw.as_bytes())),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    h.cleanup().await;
}

#[tokio::test]
#[ignore = "needs DynamoDB Local (make test-integration)"]
async fn per_minute_and_per_day_limits() {
    let h = Harness::new(PushLimits {
        per_day: 30,
        ..PushLimits::default()
    })
    .await;
    // 25 in one request: the first 20 go, 5 are rate limited.
    let tokens: Vec<String> = (0..25).map(|i| format!("phone-{i}")).collect();
    let refs: Vec<&str> = tokens.iter().map(String::as_str).collect();
    let (s, v, _) = h.signed(&body(&refs)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let statuses: Vec<&str> = v["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["status"].as_str().unwrap())
        .collect();
    assert_eq!(statuses.iter().filter(|s| **s == "sent").count(), 20);
    assert_eq!(&statuses[20..], &["rate_limited"; 5]);
    assert_eq!(h.fcm.sent().len(), 20);
    // Nothing fits any more this minute: 429 with Retry-After.
    let (s, v, retry) = h.signed(&body(&["phone-x"])).await;
    assert_eq!(
        (s, v["error"]["code"].as_str()),
        (StatusCode::TOO_MANY_REQUESTS, Some("rate_limited"))
    );
    assert_eq!(retry.as_deref(), Some("30"));
    // Next minute: the day limit (30) leaves 10.
    h.clock.advance(Duration::seconds(60));
    let (s, v, _) = h.signed(&body(&refs[..15])).await;
    assert_eq!(s, StatusCode::OK);
    let sent = v["results"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["status"] == "sent")
        .count();
    assert_eq!(sent, 10);
    h.clock.advance(Duration::seconds(60));
    let (s, _, retry) = h.signed(&body(&["phone-y"])).await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS);
    assert!(retry.unwrap().parse::<u64>().unwrap() > 3600);
    h.cleanup().await;
}

#[tokio::test]
#[ignore = "needs DynamoDB Local (make test-integration)"]
async fn alert_pictures_on_the_hubs_table() {
    use camstead_aws::DdbPictures;
    use camstead_relay::PictureStore;
    use camstead_relay::pictures::{Put, StoredPicture};
    let (client, tables) = testing::isolated_tables().await;
    let store = DdbPictures::new(client.clone(), tables.hubs.clone());
    let now = 1_791_590_400;
    let id = camstead_alerts::picture::Picture::new().unwrap().id;
    let pic = |hub: &str, at: i64| StoredPicture {
        hub_id: hub.into(),
        picture: "c2VhbGVk".into(),
        expires_at: at + camstead_alerts::picture::TTL_SECS,
    };
    assert_eq!(store.get(&id, now).await.unwrap(), None);
    assert_eq!(
        store.put(&id, &pic("hub-a", now)).await.unwrap(),
        Put::Stored
    );
    assert_eq!(store.get(&id, now).await.unwrap(), Some(pic("hub-a", now)));
    assert_eq!(
        store.put(&id, &pic("hub-a", now)).await.unwrap(),
        Put::Again
    );
    assert_eq!(
        store.put(&id, &pic("hub-b", now)).await.unwrap(),
        Put::Taken
    );
    // Expired (the table's TTL deletes late): not served, and free again.
    let later = now + camstead_alerts::picture::TTL_SECS;
    assert_eq!(store.get(&id, later).await.unwrap(), None);
    assert_eq!(
        store.put(&id, &pic("hub-b", later)).await.unwrap(),
        Put::Stored
    );
    ddb::drop_tables(&client, &tables).await;
}
