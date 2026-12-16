//! The rendezvous on DynamoDB Local: the hub key registry, and every
//! protocol scenario against the DynamoDB registry the AWS adapter uses.
//! Run with `make test-integration`.

use std::sync::Arc;

use camstead_aws::ddb::{self, testing as ddb_testing};
use camstead_aws::{DdbHubKeys, DdbRegistry};
use camstead_platform::clock::{Clock, FakeClock};
use camstead_platform::ed25519::Keypair;
use camstead_rendezvous::testing::{self, Harness};
use camstead_rendezvous::{HubKeys, KeyCheck, Limits};

#[tokio::test]
#[ignore = "needs DynamoDB Local (make test-integration)"]
async fn hub_keys_are_registered_once_and_pinned() {
    let (client, tables) = ddb_testing::isolated_tables().await;
    let keys = DdbHubKeys::new(client.clone(), tables.hubs.clone());
    let hub = uuid::Uuid::new_v4().to_string();
    let a = Keypair::generate().public_key_b64();
    let b = Keypair::generate().public_key_b64();
    assert_eq!(keys.get(&hub).await.unwrap(), None);
    assert_eq!(
        keys.register_or_check(&hub, &a, 1_000).await.unwrap(),
        KeyCheck::Registered
    );
    assert_eq!(
        keys.register_or_check(&hub, &a, 2_000).await.unwrap(),
        KeyCheck::Matches
    );
    assert_eq!(
        keys.register_or_check(&hub, &b, 3_000).await.unwrap(),
        KeyCheck::Mismatch
    );
    assert_eq!(keys.get(&hub).await.unwrap(), Some(a));
    let item = client
        .get_item()
        .table_name(&tables.hubs)
        .set_key(Some(ddb::key(format!("HUB#{hub}"), "KEY")))
        .send()
        .await
        .unwrap()
        .item
        .unwrap();
    assert_eq!(ddb::get_s(&item, "createdAt"), Some("1970-01-01T00:16:40Z"));
    assert_eq!(
        ddb::get_s(&item, "lastSeenAt"),
        Some("1970-01-01T00:33:20Z")
    );
    ddb::drop_tables(&client, &tables).await;
}

async fn ddb_harness() -> (Harness, aws_sdk_dynamodb::Client, camstead_aws::Tables) {
    let (client, tables) = ddb_testing::isolated_tables().await;
    let clock = Arc::new(FakeClock::at_rfc3339("2026-10-04T12:00:00Z"));
    let dyn_clock: Arc<dyn Clock> = clock.clone();
    let registry = Arc::new(DdbRegistry::new(
        client.clone(),
        tables.connections.clone(),
        Limits::default().session_idle_ms,
        dyn_clock,
    ));
    let keys = Arc::new(DdbHubKeys::new(client.clone(), tables.hubs.clone()));
    (Harness::new(registry, keys, clock), client, tables)
}

/// After every scenario the connections table holds only rate-limit
/// counters: no connection, hub binding, route or pointer is left behind.
async fn assert_clean(client: &aws_sdk_dynamodb::Client, table: &str) {
    let out = client.scan().table_name(table).send().await.unwrap();
    let leftovers: Vec<String> = out
        .items()
        .iter()
        .filter_map(|i| ddb::get_s(i, "pk").map(str::to_string))
        .filter(|pk| !pk.starts_with("RL#"))
        .collect();
    assert!(leftovers.is_empty(), "left behind: {leftovers:?}");
}

#[tokio::test]
#[ignore = "needs DynamoDB Local (make test-integration)"]
async fn protocol_scenarios_on_the_dynamodb_registry() {
    let (h, client, tables) = ddb_harness().await;
    testing::scenario_hub_hello_and_key_pinning(&h).await;
    testing::scenario_session_routing(&h).await;
    testing::scenario_hub_offline(&h).await;
    testing::scenario_plan_notices(&h).await;
    assert_clean(&client, &tables.connections).await;
    testing::scenario_limits(&h).await;
    ddb::drop_tables(&client, &tables).await;
}

#[tokio::test]
#[ignore = "needs DynamoDB Local (make test-integration)"]
async fn session_expiry_on_the_dynamodb_registry() {
    let (h, client, tables) = ddb_harness().await;
    testing::scenario_session_expiry(&h).await;
    ddb::drop_tables(&client, &tables).await;
}
