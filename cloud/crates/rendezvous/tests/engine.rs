//! The protocol scenarios against the in-memory registry (no DynamoDB).
//! The same scenarios run against DynamoDB Local in
//! `rendezvous_integration.rs`.

use std::sync::Arc;

use camstead_platform::clock::FakeClock;
use camstead_rendezvous::MemoryHubKeys;
use camstead_rendezvous::memory::MemoryRegistry;
use camstead_rendezvous::testing::{self, Harness};

fn harness() -> (Harness, Arc<MemoryRegistry>) {
    let registry = Arc::new(MemoryRegistry::new());
    let h = Harness::new(
        registry.clone(),
        Arc::new(MemoryHubKeys::new()),
        Arc::new(FakeClock::at_rfc3339("2026-10-04T12:00:00Z")),
    );
    (h, registry)
}

#[tokio::test]
async fn hub_hello_and_key_pinning() {
    let (h, reg) = harness();
    testing::scenario_hub_hello_and_key_pinning(&h).await;
    assert_eq!((reg.connections(), reg.sessions()), (0, 0));
}

#[tokio::test]
async fn session_routing() {
    let (h, reg) = harness();
    testing::scenario_session_routing(&h).await;
    assert_eq!((reg.connections(), reg.sessions()), (0, 0));
}

#[tokio::test]
async fn hub_offline() {
    let (h, reg) = harness();
    testing::scenario_hub_offline(&h).await;
    assert_eq!((reg.connections(), reg.sessions()), (0, 0));
}

#[tokio::test]
async fn session_expiry() {
    let (h, _) = harness();
    testing::scenario_session_expiry(&h).await;
}

#[tokio::test]
async fn limits() {
    let (h, _) = harness();
    testing::scenario_limits(&h).await;
}

#[tokio::test]
async fn plan_notices() {
    let (h, reg) = harness();
    testing::scenario_plan_notices(&h).await;
    assert_eq!((reg.connections(), reg.sessions()), (0, 0));
}

#[tokio::test]
async fn all_scenarios_share_one_registry() {
    let (h, reg) = harness();
    testing::run_all(&h).await;
    assert_eq!((reg.connections(), reg.sessions()), (0, 0));
}
