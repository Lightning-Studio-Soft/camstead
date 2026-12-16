//! `POST /v1/relay/ice` end to end: a signed hub request through the
//! router, the store, the fake TURN provider and the metering pass, from
//! `ok` to `limited`, `paused` and the next month (`contracts/relay.md`).
//! In memory here; the same scenario runs on DynamoDB Local with
//! `make test-integration`.

use std::sync::Arc;

use async_trait::async_trait;
use bytes::Bytes;
use camstead_domain::push::push_signing_input;
use camstead_domain::turn::IceServer;
use camstead_metering::status::{CLOUDFLARE_FREE_BYTES, FREE_RELAY_BYTES};
use camstead_metering::{
    DdbStore, FakeTurn, FakeUsage, FreeAllowances, IceLimits, IceState, MemoryStore, MeteringStore,
    Poller,
};
use camstead_platform::App;
use camstead_platform::clock::{Clock, FakeClock};
use camstead_platform::ed25519::Keypair;
use camstead_platform::error::ApiError;
use camstead_platform::rate_limit::RateLimiter;
use camstead_relay::turn::TurnProvider;
use camstead_rendezvous::{HubKeys, MemoryHubKeys};
use chrono::{DateTime, Duration, Utc};
use http::StatusCode;
use serde_json::{Value, json};

const STUN: &str = "stun:stun.cloudflare.com:3478";
const DEVICE: &str = "0192a8f0-0000-7000-8000-0000000000d2";

fn fixture(name: &str) -> Value {
    let path = format!(
        "{}/../../../contracts/fixtures/hub/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// Hands out the TURN entry of `ice_config_relay.json`.
struct FixtureTurn;

#[async_trait]
impl TurnProvider for FixtureTurn {
    async fn credentials(&self, _id: &str, _ttl: u32) -> Result<Vec<IceServer>, ApiError> {
        Ok(vec![
            serde_json::from_value(fixture("ice_config_relay.json")["iceServers"][1].clone())
                .unwrap(),
        ])
    }
}

struct Harness {
    app: App,
    clock: Arc<FakeClock>,
    keys: Arc<MemoryHubKeys>,
    store: Arc<dyn MeteringStore>,
    usage: Arc<FakeUsage>,
    turn: Arc<FakeTurn>,
    poller: Poller,
    hub_id: String,
    key: Keypair,
}

struct Answer {
    status: StatusCode,
    body: Value,
    headers: http::HeaderMap,
}

impl Harness {
    async fn new(
        store: Arc<dyn MeteringStore>,
        rate: RateLimiter,
        provider: Option<Arc<dyn TurnProvider>>,
    ) -> Self {
        Self::with(store, rate, provider, IceLimits::default()).await
    }

    async fn with(
        store: Arc<dyn MeteringStore>,
        rate: RateLimiter,
        provider: Option<Arc<dyn TurnProvider>>,
        limits: IceLimits,
    ) -> Self {
        let clock = Arc::new(FakeClock::at_rfc3339("2026-10-09T12:00:00Z"));
        let keys = Arc::new(MemoryHubKeys::new());
        let usage = Arc::new(FakeUsage::new());
        let turn = Arc::new(FakeTurn::new());
        let provider = provider.unwrap_or_else(|| turn.clone());
        let state = Arc::new(IceState {
            hub_keys: keys.clone(),
            provider: Some(provider.clone()),
            store: store.clone(),
            allowances: Arc::new(FreeAllowances),
            rate,
            clock: clock.clone(),
            stun_urls: vec![STUN.into()],
            limits,
        });
        let poller = Poller::new(
            store.clone(),
            usage.clone(),
            provider,
            Arc::new(FreeAllowances),
            clock.clone(),
        );
        let key = Keypair::generate();
        let hub_id = uuid::Uuid::now_v7().to_string();
        keys.register_or_check(&hub_id, &key.public_key_b64(), clock.now_secs())
            .await
            .unwrap();
        Self {
            app: App::new().mount(camstead_metering::ice::router(state).into_service()),
            clock,
            keys,
            store,
            usage,
            turn,
            poller,
            hub_id,
            key,
        }
    }

    async fn memory() -> Self {
        Self::new(Arc::new(MemoryStore::new()), RateLimiter::memory(), None).await
    }

    async fn post(&self, body: &[u8], headers: &[(&str, String)]) -> Answer {
        self.post_from("203.0.113.9", body, headers).await
    }

    async fn post_from(&self, ip: &str, body: &[u8], headers: &[(&str, String)]) -> Answer {
        let mut b = http::Request::builder()
            .method("POST")
            .uri("/v1/relay/ice")
            .header("x-camstead-source-ip", ip);
        for (k, v) in headers {
            b = b.header(*k, v);
        }
        let resp = self
            .app
            .handle(b.body(Bytes::copy_from_slice(body)).unwrap())
            .await;
        let status = resp.status();
        let headers = resp.headers().clone();
        let raw = resp.into_body().collect().await.unwrap();
        Answer {
            status,
            body: serde_json::from_slice(&raw).unwrap_or(Value::Null),
            headers,
        }
    }

    fn headers_for(&self, hub: &str, key: &Keypair, body: &[u8], ts: i64) -> Vec<(&str, String)> {
        let ts = ts.to_string();
        vec![
            ("x-camstead-hub", hub.to_string()),
            (
                "x-camstead-signature",
                key.sign_b64(push_signing_input(&ts, body).as_bytes()),
            ),
            ("x-camstead-timestamp", ts),
        ]
    }

    /// A correctly signed request from `hub`.
    async fn ask_as(&self, hub: &str, key: &Keypair) -> Answer {
        let body = json!({ "deviceId": DEVICE }).to_string();
        let headers = self.headers_for(hub, key, body.as_bytes(), self.clock.now_secs());
        self.post(body.as_bytes(), &headers).await
    }

    /// A hub nobody saw before, asking from `ip`.
    async fn new_hub_from(&self, ip: &str) -> Answer {
        let (hub, key) = self.other_hub().await;
        let body = json!({ "deviceId": DEVICE }).to_string();
        let headers = self.headers_for(&hub, &key, body.as_bytes(), self.clock.now_secs());
        self.post_from(ip, body.as_bytes(), &headers).await
    }

    async fn ask(&self) -> Answer {
        self.ask_as(&self.hub_id, &self.key).await
    }

    async fn other_hub(&self) -> (String, Keypair) {
        let key = Keypair::generate();
        let hub = uuid::Uuid::now_v7().to_string();
        self.keys
            .register_or_check(&hub, &key.public_key_b64(), self.clock.now_secs())
            .await
            .unwrap();
        (hub, key)
    }

    fn set(&self, at: &str) {
        self.clock.set(
            DateTime::parse_from_rfc3339(at)
                .unwrap()
                .with_timezone(&Utc),
        );
    }
}

fn state(a: &Answer) -> &str {
    a.body["relay"]["state"].as_str().unwrap_or_default()
}

fn has_turn(a: &Answer) -> bool {
    a.body["iceServers"]
        .as_array()
        .is_some_and(|s| s.iter().any(|s| s["username"].is_string()))
}

/// The whole month, from `ok` to the next month's reset.
async fn a_home_through_its_month(h: Harness) {
    // ok: STUN first, then TURN tagged with the hub, 6 h.
    let a = h.ask().await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.body);
    assert_eq!(
        a.headers.get("cache-control").and_then(|v| v.to_str().ok()),
        Some("no-store")
    );
    assert_eq!(a.body["iceServers"][0], json!({ "urls": [STUN] }));
    assert_eq!(
        a.body["iceServers"][1]["urls"],
        json!([camstead_metering::fake::FAKE_TURN_URL])
    );
    assert_eq!(a.body["expiresAt"], "2026-10-09T18:00:00.000Z");
    assert_eq!(
        a.body["relay"],
        json!({ "state": "ok", "usedBytes": 0, "limitBytes": 1000000000,
            "resetsAt": "2026-11-01T00:00:00.000Z" })
    );
    assert_eq!(
        h.turn.issued(),
        vec![(h.hub_id.clone(), "fake-1".to_string(), 21_600)]
    );

    // warning at 80 % (read by the hourly pass).
    h.clock.advance(Duration::hours(1));
    h.usage.set(&h.hub_id, 820_000_000);
    h.poller.run_once().await.unwrap();
    let a = h.ask().await;
    assert_eq!((state(&a), has_turn(&a)), ("warning", true));
    assert_eq!(a.body["relay"]["usedBytes"], 820_000_000);

    // limited: TURN still, within the control budget.
    h.clock.advance(Duration::hours(1));
    h.usage.set(&h.hub_id, FREE_RELAY_BYTES + 50_000_000);
    let r = h.poller.run_once().await.unwrap();
    assert_eq!(r.revoked, 0);
    let a = h.ask().await;
    assert_eq!((state(&a), has_turn(&a)), ("limited", true));

    // Control budget spent: every live credential revoked, STUN only, and
    // nothing to renew before the 1st.
    h.clock.advance(Duration::hours(1));
    h.usage.set(&h.hub_id, FREE_RELAY_BYTES + 100_000_000);
    let r = h.poller.run_once().await.unwrap();
    assert_eq!(r.revoked, 3);
    let mut revoked = h.turn.revoked();
    revoked.sort();
    assert_eq!(revoked, vec!["fake-1", "fake-2", "fake-3"]);
    let a = h.ask().await;
    assert_eq!((state(&a), has_turn(&a)), ("limited", false));
    assert_eq!(a.body["iceServers"], json!([{ "urls": [STUN] }]));
    assert_eq!(a.body["expiresAt"], "2026-10-09T21:00:00.000Z");
    assert_eq!(h.turn.issued().len(), 3, "no new credentials");
    // Near the end of the month the answer expires with the month.
    h.set("2026-10-31T20:00:00Z");
    assert_eq!(h.ask().await.body["expiresAt"], "2026-11-01T00:00:00.000Z");

    // The budget guard: another home pushes the month past $50.
    h.poller.run_once().await.unwrap();
    let (big, big_key) = h.other_hub().await;
    assert_eq!(state(&h.ask_as(&big, &big_key).await), "ok");
    h.usage.set(&big, 2 * CLOUDFLARE_FREE_BYTES + 1_000_000_000);
    let r = h.poller.run_once().await.unwrap();
    assert!(r.paused);
    let (fresh, fresh_key) = h.other_hub().await;
    let a = h.ask_as(&fresh, &fresh_key).await;
    assert_eq!((state(&a), has_turn(&a)), ("paused", false));
    assert_eq!(a.body["relay"]["usedBytes"], 0);

    // The 1st: everything starts again.
    h.set("2026-11-01T00:05:00Z");
    h.usage.set(&h.hub_id, 0);
    h.usage.set(&big, 0);
    h.poller.run_once().await.unwrap();
    let a = h.ask().await;
    assert_eq!((state(&a), has_turn(&a)), ("ok", true));
    assert_eq!(a.body["relay"]["usedBytes"], 0);
    assert_eq!(a.body["relay"]["resetsAt"], "2026-12-01T00:00:00.000Z");
    let r = h.poller.run_once().await.unwrap();
    assert_eq!((r.month.as_str(), r.hubs, r.paused), ("2026-11", 1, false));
    assert!(h.store.usage("2026-11", &h.hub_id).await.unwrap().is_some());
}

#[tokio::test]
async fn a_home_through_its_month_in_memory() {
    a_home_through_its_month(Harness::memory().await).await;
}

#[tokio::test]
#[ignore = "needs DynamoDB Local (make test-integration)"]
async fn a_home_through_its_month_on_dynamodb() {
    let (client, tables) = camstead_aws::ddb::testing::isolated_tables().await;
    let h = Harness::new(
        Arc::new(DdbStore::new(client.clone(), tables.hubs.clone())),
        camstead_aws::rate_limiter(client.clone(), tables.hubs.clone()),
        None,
    )
    .await;
    a_home_through_its_month(h).await;
    camstead_aws::ddb::drop_tables(&client, &tables).await;
}

#[tokio::test]
async fn answers_match_the_contract_fixtures() {
    // warning, with TURN.
    // The fixtures expire after 24 h, as with paid relay.
    let limits = IceLimits {
        free_ttl_secs: 86_400,
        ..IceLimits::default()
    };
    let h = Harness::with(
        Arc::new(MemoryStore::new()),
        RateLimiter::memory(),
        Some(Arc::new(FixtureTurn)),
        limits,
    )
    .await;
    h.store
        .set_usage(
            "2026-10",
            &h.hub_id,
            820_000_000,
            camstead_domain::relay::RelayState::Warning,
            h.clock.now_secs(),
        )
        .await
        .unwrap();
    assert_eq!(h.ask().await.body, fixture("ice_config_relay.json"));

    // limited, control budget spent.
    let h = Harness::with(
        Arc::new(MemoryStore::new()),
        RateLimiter::memory(),
        None,
        limits,
    )
    .await;
    h.store
        .set_usage(
            "2026-10",
            &h.hub_id,
            1_104_000_000,
            camstead_domain::relay::RelayState::Limited,
            h.clock.now_secs(),
        )
        .await
        .unwrap();
    assert_eq!(h.ask().await.body, fixture("ice_config_limited.json"));

    // unavailable: no provider.
    let clock = Arc::new(FakeClock::at_rfc3339("2026-10-09T12:00:00Z"));
    let keys = Arc::new(MemoryHubKeys::new());
    let key = Keypair::generate();
    let hub = uuid::Uuid::now_v7().to_string();
    keys.register_or_check(&hub, &key.public_key_b64(), 0)
        .await
        .unwrap();
    let state = Arc::new(IceState {
        hub_keys: keys,
        provider: None,
        store: Arc::new(MemoryStore::new()),
        allowances: Arc::new(FreeAllowances),
        rate: RateLimiter::memory(),
        clock: clock.clone(),
        stun_urls: vec![STUN.into()],
        limits: IceLimits::default(),
    });
    let mut u = Harness::memory().await;
    u.app = App::new().mount(camstead_metering::ice::router(state).into_service());
    u.hub_id = hub;
    u.key = key;
    assert_eq!(u.ask().await.body, fixture("ice_config_unavailable.json"));
}

#[tokio::test]
async fn only_registered_hubs_with_good_signatures() {
    let h = Harness::memory().await;
    let body = json!({ "deviceId": DEVICE }).to_string();
    let now = h.clock.now_secs();
    let code = |a: &Answer| {
        (
            a.status,
            a.body["error"]["code"]
                .as_str()
                .unwrap_or_default()
                .to_string(),
        )
    };
    let bad = (StatusCode::UNAUTHORIZED, "bad_signature".to_string());

    // Unknown hub.
    let stranger = uuid::Uuid::now_v7().to_string();
    let a = h
        .post(
            body.as_bytes(),
            &h.headers_for(&stranger, &h.key, body.as_bytes(), now),
        )
        .await;
    assert_eq!(code(&a), bad);
    // Stale timestamp, correctly signed.
    let a = h
        .post(
            body.as_bytes(),
            &h.headers_for(&h.hub_id, &h.key, body.as_bytes(), now - 301),
        )
        .await;
    assert_eq!(code(&a), bad);
    // Someone else's key.
    let a = h
        .post(
            body.as_bytes(),
            &h.headers_for(&h.hub_id, &Keypair::generate(), body.as_bytes(), now),
        )
        .await;
    assert_eq!(code(&a), bad);
    // No headers at all.
    assert_eq!(code(&h.post(body.as_bytes(), &[]).await), bad);
    assert!(h.turn.issued().is_empty());

    // Signed, but not a request.
    for raw in ["{}", "{\"deviceId\":\"\"}", "nope"] {
        let a = h
            .post(
                raw.as_bytes(),
                &h.headers_for(&h.hub_id, &h.key, raw.as_bytes(), now),
            )
            .await;
        assert_eq!(a.status, StatusCode::BAD_REQUEST, "{raw}");
    }
    assert_eq!(h.ask().await.status, StatusCode::OK);
}

#[tokio::test]
async fn one_hundred_twenty_an_hour_per_hub() {
    let h = Harness::with(
        Arc::new(MemoryStore::new()),
        RateLimiter::memory(),
        None,
        IceLimits {
            free_per_hour: 1_000,
            ..IceLimits::default()
        },
    )
    .await;
    // Start of an hour window, so the 120 land in one window.
    h.set("2026-10-09T13:00:00Z");
    for i in 0..120 {
        assert_eq!(h.ask().await.status, StatusCode::OK, "request {i}");
    }
    let a = h.ask().await;
    assert_eq!(a.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(a.body["error"]["code"], "rate_limited");
    assert_eq!(
        a.headers.get("retry-after").and_then(|v| v.to_str().ok()),
        Some("3600")
    );
    // Another hub isn't affected; the next hour is fresh.
    let (other, key) = h.other_hub().await;
    assert_eq!(h.ask_as(&other, &key).await.status, StatusCode::OK);
    h.clock.advance(Duration::hours(1));
    assert_eq!(h.ask().await.status, StatusCode::OK);
}

#[tokio::test]
async fn a_provider_outage_is_a_502_not_a_silent_answer() {
    let h = Harness::memory().await;
    h.turn.fail(true);
    let a = h.ask().await;
    assert_eq!(a.status, StatusCode::BAD_GATEWAY);
    assert_eq!(a.body["error"]["code"], "provider_error");
    h.turn.fail(false);
    assert_eq!(h.ask().await.status, StatusCode::OK);
}

#[tokio::test]
async fn forty_free_credentials_an_hour_per_hub() {
    let h = Harness::memory().await;
    h.set("2026-10-09T13:00:00Z");
    for i in 0..40 {
        assert!(has_turn(&h.ask().await), "request {i}");
    }
    assert_eq!(h.ask().await.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(h.turn.issued().len(), 40);
    h.clock.advance(Duration::hours(1));
    assert!(has_turn(&h.ask().await));
}

#[tokio::test]
async fn hubs_new_to_the_relay_are_capped_per_source_and_overall() {
    let h = Harness::with(
        Arc::new(MemoryStore::new()),
        RateLimiter::memory(),
        None,
        IceLimits {
            new_per_hour: 10,
            ..IceLimits::default()
        },
    )
    .await;
    h.set("2026-10-09T13:00:00Z");
    for i in 0..6 {
        let a = h.new_hub_from("198.51.100.7").await;
        assert!(has_turn(&a), "hub {i}: {}", a.body);
    }
    for _ in 0..20 {
        let a = h.new_hub_from("198.51.100.7").await;
        assert_eq!(a.status, StatusCode::TOO_MANY_REQUESTS);
    }
    // The refused ones didn't use up everyone's: four more fit. An IPv6
    // /64 is one source.
    for i in 0..4 {
        let a = h.new_hub_from(&format!("2001:db8:0:{i}::1")).await;
        assert!(has_turn(&a), "source {i}");
    }
    let a = h.new_hub_from("192.0.2.44").await;
    assert_eq!(a.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(h.turn.issued().len(), 10);
    // Another hour.
    h.clock.advance(Duration::hours(1));
    assert!(has_turn(&h.new_hub_from("192.0.2.44").await));
}

#[tokio::test]
async fn a_home_of_last_month_isnt_new_on_the_first() {
    let h = Harness::with(
        Arc::new(MemoryStore::new()),
        RateLimiter::memory(),
        None,
        IceLimits {
            new_per_hour: 1,
            ..IceLimits::default()
        },
    )
    .await;
    h.set("2026-10-31T23:30:00Z");
    assert!(has_turn(&h.ask().await));
    h.set("2026-11-01T00:10:00Z");
    assert!(
        has_turn(&h.new_hub_from("192.0.2.1").await),
        "the one new hub"
    );
    assert_eq!(
        h.new_hub_from("192.0.2.2").await.status,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert!(has_turn(&h.ask().await), "known from last month");
}

#[tokio::test]
async fn free_relay_waits_while_nothing_reads_its_usage() {
    let h = Harness::memory().await;
    assert!(has_turn(&h.ask().await));
    h.poller.run_once().await.unwrap();
    h.clock.advance(Duration::hours(2));
    assert!(has_turn(&h.ask().await), "a late pass is fine");
    h.clock.advance(Duration::minutes(1));
    let a = h.ask().await;
    assert_eq!((state(&a), has_turn(&a)), ("paused", false));
    assert!(
        !has_turn(&h.new_hub_from("192.0.2.1").await),
        "a new hub too"
    );
    // An outage of the analytics is the same; the next reading ends it.
    h.usage.fail_account(true);
    h.usage.fail(&h.hub_id);
    h.poller.run_once().await.unwrap();
    assert!(!has_turn(&h.ask().await));
    h.usage.fail_account(false);
    h.poller.run_once().await.unwrap();
    assert!(has_turn(&h.ask().await));
}

#[tokio::test]
async fn a_hub_never_read_gets_nothing_new_once_its_credentials_expired() {
    // No pass ever ran.
    let h = Harness::memory().await;
    assert!(has_turn(&h.ask().await));
    h.clock.advance(Duration::hours(7));
    let a = h.ask().await;
    assert_eq!((state(&a), has_turn(&a)), ("paused", false));
}
