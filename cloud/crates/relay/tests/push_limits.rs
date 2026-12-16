//! Higher alert limits (ADR 0016): a hub whose owner account has Plus
//! pushes 60 alerts a minute and 5000 a day; free hubs, unlinked hubs and
//! the self-hosted helper keep 20 and 500. In memory.

use std::sync::Arc;

use bytes::Bytes;
use camstead_domain::plans::{Entitlements, Features, Plan, PlanState};
use camstead_domain::push::push_signing_input;
use camstead_plans::{HubPlans, MemoryEntitlements, MemoryHubOwners};
use camstead_platform::App;
use camstead_platform::clock::{Clock, FakeClock};
use camstead_platform::ed25519::{self, Keypair};
use camstead_platform::idempotency::Idempotency;
use camstead_platform::rate_limit::RateLimiter;
use camstead_relay::{FakeFcm, PushLimits, PushState};
use camstead_rendezvous::{HubKeys, MemoryHubKeys};
use http::StatusCode;
use serde_json::{Value, json};

struct H {
    app: App,
    clock: Arc<FakeClock>,
    hub: String,
    key: Keypair,
    owners: Arc<MemoryHubOwners>,
    plans: Arc<MemoryEntitlements>,
}

impl H {
    async fn new(with_plans: bool) -> Self {
        let clock = Arc::new(FakeClock::at_rfc3339("2026-10-12T16:00:30Z"));
        let dyn_clock: Arc<dyn Clock> = clock.clone();
        let keys = Arc::new(MemoryHubKeys::default());
        let hub = uuid::Uuid::now_v7().to_string();
        let key = Keypair::generate();
        keys.register_or_check(&hub, &key.public_key_b64(), clock.now_secs())
            .await
            .unwrap();
        let owners = Arc::new(MemoryHubOwners::default());
        let plans = Arc::new(MemoryEntitlements::default());
        let state = Arc::new(PushState {
            hub_keys: keys,
            fcm: Arc::new(FakeFcm::new()),
            rate: RateLimiter::memory(),
            answers: Idempotency::memory(),
            clock: dyn_clock.clone(),
            limits: PushLimits::default(),
            plans: with_plans
                .then(|| Arc::new(HubPlans::new(owners.clone(), plans.clone(), dyn_clock))),
        });
        Self {
            app: App::new().mount(camstead_relay::push::router(state).into_service()),
            clock,
            hub,
            key,
            owners,
            plans,
        }
    }

    /// Sends `n` messages in one request: how many were sent (or the 429).
    async fn push(&self, n: usize, tag: &str) -> Result<usize, StatusCode> {
        let messages: Vec<Value> = (0..n)
            .map(|i| {
                json!({ "provider": "fcm", "token": format!("{tag}-{i}"), "priority": "high",
                    "ciphertext": ed25519::encode_b64url(&[i as u8; 96]) })
            })
            .collect();
        let raw = json!({ "messages": messages }).to_string();
        let ts = self.clock.now_secs().to_string();
        let req = http::Request::builder()
            .method("POST")
            .uri("/v1/relay/push")
            .header("x-camstead-source-ip", "203.0.113.7")
            .header("x-camstead-hub", &self.hub)
            .header("x-camstead-timestamp", &ts)
            .header(
                "x-camstead-signature",
                self.key
                    .sign_b64(push_signing_input(&ts, raw.as_bytes()).as_bytes()),
            )
            .body(Bytes::from(raw))
            .unwrap();
        let resp = self.app.handle(req).await;
        let status = resp.status();
        let body: Value =
            serde_json::from_slice(&resp.into_body().collect().await.unwrap()).unwrap();
        if status != StatusCode::OK {
            return Err(status);
        }
        Ok(body["results"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["status"] == "sent")
            .count())
    }
}

fn plus() -> Entitlements {
    let mut e = Entitlements::free();
    e.plan = Plan::Plus;
    e.state = PlanState::Active;
    e.features = Features::PLUS;
    e
}

#[tokio::test]
async fn free_hubs_send_20_a_minute() {
    let h = H::new(true).await;
    // Linked, but the owner has nothing bought.
    h.owners.link(&h.hub, "acct");
    assert_eq!(h.push(25, "a").await, Ok(20));
    assert_eq!(h.push(1, "b").await, Err(StatusCode::TOO_MANY_REQUESTS));
}

#[tokio::test]
async fn plus_hubs_send_60_a_minute_and_5000_a_day() {
    let h = H::new(true).await;
    h.owners.link(&h.hub, "acct");
    h.plans.set("acct", plus());
    assert_eq!(h.push(70, "a").await, Ok(60));
    assert_eq!(h.push(1, "b").await, Err(StatusCode::TOO_MANY_REQUESTS));
    // The day's 5000: 82 more minutes of 60 make 4980, then 20 fit.
    for minute in 0..82 {
        h.clock.advance(chrono::Duration::seconds(60));
        assert_eq!(h.push(60, &format!("m{minute}")).await, Ok(60));
    }
    h.clock.advance(chrono::Duration::seconds(60));
    assert_eq!(h.push(60, "last").await, Ok(20));
}

#[tokio::test]
async fn a_plan_that_ended_is_back_to_free_within_a_minute() {
    let h = H::new(true).await;
    h.owners.link(&h.hub, "acct");
    h.plans.set("acct", plus());
    assert_eq!(h.push(30, "a").await, Ok(30));
    let mut ended = plus();
    ended.state = PlanState::Expired;
    h.plans.set("acct", ended);
    // The plan is read once a minute; the next minute counts afresh.
    h.clock.advance(chrono::Duration::seconds(60));
    assert_eq!(h.push(30, "b").await, Ok(20));
}

#[tokio::test]
async fn without_accounts_every_hub_has_the_free_limits() {
    let h = H::new(false).await;
    h.owners.link(&h.hub, "acct");
    h.plans.set("acct", plus());
    assert_eq!(h.push(25, "a").await, Ok(20));
}
