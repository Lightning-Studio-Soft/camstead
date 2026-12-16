//! `DdbHomes` against DynamoDB Local: the same scenarios the memory store
//! passes (`camstead_homes::testing`), plus the account email lookup.
//! `make test-integration`.

use std::sync::Arc;

use camstead_aws::ddb::{self, testing};
use camstead_aws::{DdbAccounts, DdbAlertChannels, DdbHomes};
use camstead_homes::store::HomeStore;
use camstead_homes::{Accounts, StoreOwners};
use camstead_plans::HubOwners;
use camstead_relay::alert_store::{AlertChannel, AlertChannels};

#[tokio::test]
#[ignore = "needs DynamoDB Local (make test-integration)"]
async fn ddb_homes_pass_the_store_scenarios() {
    let (client, tables) = testing::isolated_tables().await;
    let store = DdbHomes::new(client.clone(), tables.hubs.clone());
    camstead_homes::testing::store_scenarios(&store).await;
    ddb::drop_tables(&client, &tables).await;
}

#[tokio::test]
#[ignore = "needs DynamoDB Local (make test-integration)"]
async fn a_linked_hub_names_its_owner() {
    let (client, tables) = testing::isolated_tables().await;
    let store: Arc<dyn HomeStore> = Arc::new(DdbHomes::new(client.clone(), tables.hubs.clone()));
    let at = chrono::Utc::now();
    store
        .put_link(&camstead_homes::testing::link("hub-1", "acct-1", at))
        .await
        .unwrap();
    let owners = StoreOwners(store.clone());
    assert_eq!(
        owners.owner_of("hub-1").await.unwrap().as_deref(),
        Some("acct-1")
    );
    assert_eq!(owners.owner_of("hub-2").await.unwrap(), None);
    ddb::drop_tables(&client, &tables).await;
}

#[tokio::test]
#[ignore = "needs DynamoDB Local (make test-integration)"]
async fn account_emails_come_from_live_profiles() {
    let (client, tables) = testing::isolated_tables().await;
    let put = |id: &str, email: Option<&str>, deleted: bool| {
        let mut item = ddb::key(format!("USER#{id}"), "PROFILE");
        item.insert("id".into(), ddb::s(id));
        if let Some(e) = email {
            item.insert("email".into(), ddb::s(e));
        }
        item.insert("deleted".into(), ddb::b(deleted));
        client
            .put_item()
            .table_name(&tables.identity)
            .set_item(Some(item))
            .send()
    };
    put("u1", Some("sam@example.com"), false).await.unwrap();
    put("u2", Some("gone@example.com"), true).await.unwrap();
    put("u3", None, false).await.unwrap();
    let accounts = DdbAccounts::new(client.clone(), tables.identity.clone());
    assert_eq!(
        accounts.email("u1").await.unwrap().as_deref(),
        Some("sam@example.com")
    );
    assert_eq!(accounts.email("u2").await.unwrap(), None, "deleted");
    assert_eq!(accounts.email("u3").await.unwrap(), None);
    assert_eq!(accounts.email("nobody").await.unwrap(), None);
    ddb::drop_tables(&client, &tables).await;
}

#[tokio::test]
#[ignore = "needs DynamoDB Local (make test-integration)"]
async fn alert_channels_expire_and_are_found_by_their_hub() {
    let (client, tables) = testing::isolated_tables().await;
    let store = DdbAlertChannels::new(client.clone(), tables.hubs.clone());
    let channel = |id: &str, hub: &str| AlertChannel {
        id: id.into(),
        hub_id: hub.into(),
        camera_name: "Garden".into(),
        expires_at: 4_000_000_000,
        ..Default::default()
    };
    for c in [
        channel("c1", "h1"),
        channel("c2", "h1"),
        channel("c3", "h2"),
    ] {
        store.put(&c).await.unwrap();
    }
    assert_eq!(store.get("c1").await.unwrap(), Some(channel("c1", "h1")));
    assert_eq!(store.of_hub("h1").await.unwrap(), ["c1", "c2"]);

    store.keep("c1", 4_000_086_400).await.unwrap();
    let kept = store.get("c1").await.unwrap().unwrap();
    assert_eq!(kept.expires_at, 4_000_086_400);
    assert_eq!(kept.camera_name, "Garden");
    // Both items carry the ttl DynamoDB deletes them by.
    for (pk, sk) in [("ALERT#c1", "CH"), ("ALERT#HUB#h1", "c1")] {
        let item = client
            .get_item()
            .table_name(&tables.hubs)
            .set_key(Some(ddb::key(pk, sk)))
            .send()
            .await
            .unwrap()
            .item
            .unwrap();
        assert_eq!(ddb::get_n::<i64>(&item, ddb::TTL), Some(4_000_086_400));
    }

    store.delete("c1").await.unwrap();
    assert_eq!(store.get("c1").await.unwrap(), None);
    assert_eq!(store.of_hub("h1").await.unwrap(), ["c2"]);
    // Closed meanwhile: it stays closed.
    store.keep("c1", 4_100_000_000).await.unwrap();
    assert_eq!(store.get("c1").await.unwrap(), None);
    assert_eq!(store.of_hub("h1").await.unwrap(), ["c2"]);
    ddb::drop_tables(&client, &tables).await;
}
