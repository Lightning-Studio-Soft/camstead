//! The paid relay allowance end to end (contracts/purchases.md → Relay
//! allowance of a linked hub): a signed `POST /v1/relay/ice` and the
//! hourly pass over `AccountAllowances`, with purchases applied through
//! `Commerce` as the purchase routes do.

use std::sync::Arc;

use bytes::Bytes;
use camstead_commerce::catalog::Product;
use camstead_commerce::purchases::{Renewal, VerifiedPurchase};
use camstead_commerce::rows::StoreName;
use camstead_commerce::{
    AccountAllowances, AnyAccount, Commerce, CommerceStore, MemoryCommerce, StoreUpdate,
};
use camstead_domain::plans::GB;
use camstead_domain::push::push_signing_input;
use camstead_metering::{
    Allowance, Allowances, FakeTurn, FakeUsage, IceLimits, IceState, MemoryStore, Poller,
};
use camstead_plans::MemoryHubOwners;
use camstead_platform::App;
use camstead_platform::clock::{Clock, FakeClock};
use camstead_platform::ed25519::Keypair;
use camstead_platform::rate_limit::RateLimiter;
use camstead_rendezvous::{HubKeys, MemoryHubKeys};
use chrono::{DateTime, Utc};
use http::StatusCode;
use serde_json::{Value, json};

const DEVICE: &str = "0192a8f0-0000-7000-8000-0000000000d2";

struct H {
    app: App,
    clock: Arc<FakeClock>,
    usage: Arc<FakeUsage>,
    poller: Poller,
    owners: Arc<MemoryHubOwners>,
    commerce: Arc<Commerce>,
    allowances: Arc<AccountAllowances>,
    hub: String,
    key: Keypair,
    n: std::sync::atomic::AtomicU32,
}

fn at(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
}

impl H {
    async fn new(store: Arc<dyn CommerceStore>) -> Self {
        let clock = Arc::new(FakeClock::at_rfc3339("2026-10-12T12:00:00Z"));
        let keys = Arc::new(MemoryHubKeys::new());
        let usage = Arc::new(FakeUsage::new());
        let turn = Arc::new(FakeTurn::new());
        let metering = Arc::new(MemoryStore::new());
        let owners = Arc::new(MemoryHubOwners::default());
        let commerce = Arc::new(Commerce::new(store, Arc::new(AnyAccount), clock.clone()));
        let allowances = Arc::new(AccountAllowances::new(owners.clone(), commerce.clone()));
        let state = Arc::new(IceState {
            hub_keys: keys.clone(),
            provider: Some(turn.clone()),
            store: metering.clone(),
            allowances: allowances.clone(),
            rate: RateLimiter::memory(),
            clock: clock.clone(),
            stun_urls: vec!["stun:stun.cloudflare.com:3478".into()],
            limits: IceLimits::default(),
        });
        let poller = Poller::new(
            metering,
            usage.clone(),
            turn,
            allowances.clone(),
            clock.clone(),
        );
        let key = Keypair::generate();
        let hub = uuid::Uuid::now_v7().to_string();
        keys.register_or_check(&hub, &key.public_key_b64(), clock.now_secs())
            .await
            .unwrap();
        Self {
            app: App::new().mount(camstead_metering::ice::router(state).into_service()),
            clock,
            usage,
            poller,
            owners,
            commerce,
            allowances,
            hub,
            key,
            n: Default::default(),
        }
    }

    /// The hub asks for a device's ICE servers: (state, limitBytes, TURN?).
    async fn ask(&self) -> (String, u64, bool) {
        let body = json!({ "deviceId": DEVICE }).to_string();
        let ts = self.clock.now_secs().to_string();
        let req = http::Request::builder()
            .method("POST")
            .uri("/v1/relay/ice")
            .header("x-camstead-source-ip", "203.0.113.9")
            .header("x-camstead-hub", &self.hub)
            .header("x-camstead-timestamp", &ts)
            .header(
                "x-camstead-signature",
                self.key
                    .sign_b64(push_signing_input(&ts, body.as_bytes()).as_bytes()),
            )
            .body(Bytes::from(body))
            .unwrap();
        let resp = self.app.handle(req).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let v: Value = serde_json::from_slice(&resp.into_body().collect().await.unwrap()).unwrap();
        let turn = v["iceServers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["username"].is_string());
        (
            v["relay"]["state"].as_str().unwrap().to_string(),
            v["relay"]["limitBytes"].as_u64().unwrap_or(0),
            turn,
        )
    }

    /// The hub relayed `bytes` this month so far; an hourly pass reads it
    /// (the hub asks first, so it's on this month's list).
    async fn used(&self, bytes: u64) {
        self.ask().await;
        self.usage.set(&self.hub, bytes);
        self.poller.run_once().await.unwrap();
    }

    fn buy(&self, product: Product) -> VerifiedPurchase {
        let n = self.n.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let now = self.clock.now_secs();
        VerifiedPurchase {
            store: StoreName::Apple,
            product,
            transaction_id: format!("t{n}"),
            original_id: format!("o{n}"),
            linked_original_id: None,
            purchased_at: now,
            expires_at: product.period_secs().map(|p| now + p),
            trial: false,
            renewal: product.is_subscription().then_some(Renewal {
                renews: true,
                grace_until: None,
                hold_until: None,
            }),
            revoked_at: None,
            account_token: None,
            signed_at: now,
            current: false,
            sandbox: false,
        }
    }

    async fn topups(&self, account: &str) -> u64 {
        self.commerce
            .entitlements(account)
            .await
            .unwrap()
            .relay
            .topup_bytes
    }
}

#[tokio::test]
async fn an_unlinked_hub_stays_free_and_a_linked_one_gets_its_owners_relay() {
    let h = H::new(Arc::new(MemoryCommerce::new())).await;
    assert_eq!(h.ask().await, ("ok".into(), GB, true));
    let a = uuid::Uuid::now_v7().to_string();
    h.owners.link(&h.hub, &a);
    // Linked, nothing bought: free.
    assert_eq!(
        h.allowances.allowance(&h.hub, "2026-10").await.unwrap(),
        Allowance::FREE
    );
    h.commerce
        .purchase(&a, &h.buy(Product::PlusYearly), false)
        .await
        .unwrap();
    h.commerce
        .purchase(&a, &h.buy(Product::Extra(25)), false)
        .await
        .unwrap();
    assert_eq!(h.ask().await, ("ok".into(), 45 * GB, true));
    let paid = h.allowances.allowance(&h.hub, "2026-10").await.unwrap();
    assert_eq!(
        paid,
        Allowance {
            limit_bytes: 45 * GB,
            free: false
        }
    );
    h.owners.unlink(&h.hub);
    assert_eq!(h.ask().await.1, GB);
}

/// Top-ups are used only past the month's amount, charged once per byte,
/// shared by the account's hubs, and they last across months.
#[tokio::test]
async fn top_ups_are_consumed_past_the_monthly_amount_across_months() {
    let h = H::new(Arc::new(MemoryCommerce::new())).await;
    let a = uuid::Uuid::now_v7().to_string();
    h.owners.link(&h.hub, &a);
    for _ in 0..2 {
        h.commerce
            .purchase(&a, &h.buy(Product::Topup10), false)
            .await
            .unwrap();
    }
    assert_eq!(h.topups(&a).await, 20 * GB);
    // Within the free 1 GB: nothing charged; the limit counts the top-ups.
    h.used(800_000_000).await;
    assert_eq!(h.topups(&a).await, 20 * GB);
    assert_eq!(h.ask().await, ("ok".into(), 21 * GB, true));
    // 4 GB: 3 GB charged; the pass running again charges nothing more.
    h.used(4 * GB).await;
    h.poller.run_once().await.unwrap();
    assert_eq!(h.topups(&a).await, 17 * GB);
    assert_eq!(h.ask().await.1, 21 * GB, "monthly + charged + left");
    // Another hub of the same account shares them.
    let other = uuid::Uuid::now_v7().to_string();
    h.owners.link(&other, &a);
    h.allowances
        .settle(&other, "2026-10", 3 * GB)
        .await
        .unwrap();
    assert_eq!(h.topups(&a).await, 15 * GB);
    // Past everything: limited, the control budget, then no TURN.
    h.used(22 * GB).await;
    assert_eq!(h.topups(&a).await, 0);
    let (state, limit, turn) = h.ask().await;
    assert_eq!((state.as_str(), limit, turn), ("limited", 19 * GB, false));

    // November: the month starts from zero; what's left carries over (0).
    h.clock.set(at("2026-11-01T00:30:00Z"));
    h.usage.set(&h.hub, 0);
    h.poller.run_once().await.unwrap();
    assert_eq!(h.ask().await, ("ok".into(), GB, true));
    h.commerce
        .purchase(&a, &h.buy(Product::Topup10), false)
        .await
        .unwrap();
    h.used(2 * GB).await;
    assert_eq!(h.topups(&a).await, 9 * GB);
    // December: 9 GB still there (they never expire).
    h.clock.set(at("2026-12-03T00:00:00Z"));
    assert_eq!(h.topups(&a).await, 9 * GB);
    assert_eq!(h.ask().await.1, 10 * GB);
}

/// At the limit, a purchase lifts it on the very next request (not the
/// next pass), and a plan bought after top-ups were charged gives
/// the charge back.
#[tokio::test]
async fn buying_at_the_limit_lifts_it_at_once() {
    let h = H::new(Arc::new(MemoryCommerce::new())).await;
    let a = uuid::Uuid::now_v7().to_string();
    h.owners.link(&h.hub, &a);
    h.used(1_200_000_000).await;
    assert_eq!(h.ask().await, ("limited".into(), GB, false));
    // A top-up: TURN again, no pass needed.
    h.commerce
        .purchase(&a, &h.buy(Product::Topup10), false)
        .await
        .unwrap();
    let (state, limit, turn) = h.ask().await;
    assert_eq!((state.as_str(), limit, turn), ("ok", 11 * GB, true));
    h.used(1_200_000_000).await;
    assert_eq!(h.topups(&a).await, 10 * GB - 200_000_000);
    // Plus: 20 GB a month, and the 200 MB charged come back.
    h.commerce
        .purchase(&a, &h.buy(Product::PlusMonthly), false)
        .await
        .unwrap();
    assert_eq!(h.ask().await.0, "ok");
    h.poller.run_once().await.unwrap();
    assert_eq!(h.topups(&a).await, 10 * GB);
    assert_eq!(h.ask().await.1, 30 * GB);
}

/// A refund drops the account back to free at once; what was bought
/// separately (top-ups) stays, and nothing else changes.
#[tokio::test]
async fn a_refunded_plan_drops_back_to_free_with_nothing_else_lost() {
    let h = H::new(Arc::new(MemoryCommerce::new())).await;
    let a = uuid::Uuid::now_v7().to_string();
    h.owners.link(&h.hub, &a);
    let plus = h.buy(Product::PlusYearly);
    h.commerce.purchase(&a, &plus, false).await.unwrap();
    h.commerce
        .purchase(&a, &h.buy(Product::Topup10), false)
        .await
        .unwrap();
    assert_eq!(h.ask().await.1, 30 * GB);
    h.commerce
        .update(StoreName::Apple, &plus.original_id, StoreUpdate::Refunded)
        .await
        .unwrap();
    let e = h.commerce.entitlements(&a).await.unwrap();
    assert_eq!(
        (
            e.state,
            e.relay.monthly_bytes,
            e.relay.topup_bytes,
            e.features.hub_backup
        ),
        (
            camstead_domain::plans::PlanState::Refunded,
            GB,
            10 * GB,
            false
        )
    );
    assert_eq!(h.ask().await, ("ok".into(), 11 * GB, true));
    // A top-up refund takes what's left of it.
    let t = h.buy(Product::Topup10);
    h.commerce.purchase(&a, &t, false).await.unwrap();
    h.commerce
        .update(StoreName::Apple, &t.original_id, StoreUpdate::Refunded)
        .await
        .unwrap();
    assert_eq!(h.topups(&a).await, 10 * GB);
}

#[tokio::test]
#[ignore = "needs DynamoDB Local (make test-integration)"]
async fn top_ups_on_dynamodb() {
    let (client, tables) = camstead_aws::ddb::testing::isolated_tables().await;
    let h = H::new(Arc::new(camstead_commerce::DdbCommerce::new(
        client.clone(),
        tables.commerce.clone(),
    )))
    .await;
    let a = uuid::Uuid::now_v7().to_string();
    h.owners.link(&h.hub, &a);
    h.commerce
        .purchase(&a, &h.buy(Product::Topup10), false)
        .await
        .unwrap();
    h.used(1_200_000_000).await;
    h.poller.run_once().await.unwrap();
    assert_eq!(h.topups(&a).await, 10 * GB - 200_000_000);
    h.commerce
        .purchase(&a, &h.buy(Product::PlusMonthly), false)
        .await
        .unwrap();
    h.used(1_200_000_000).await;
    assert_eq!(h.topups(&a).await, 10 * GB);
    assert_eq!(h.ask().await, ("ok".into(), 30 * GB, true));
    camstead_aws::ddb::drop_tables(&client, &tables).await;
}
